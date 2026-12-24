//! PrjPcb: INI text. Documents are `[DocumentN]` sections with `DocumentPath=`.

use tr_model::sch::{DocKind, Project, ProjectDoc};

pub fn kind_of(path: &str) -> DocKind {
    let l = path.to_ascii_lowercase();
    if l.ends_with(".schdoc") {
        DocKind::Schematic
    } else if l.ends_with(".pcbdoc") {
        DocKind::Pcb
    } else if l.ends_with(".outjob") {
        DocKind::OutJob
    } else if l.ends_with(".schlib") || l.ends_with(".pcblib") || l.ends_with(".intlib") {
        DocKind::Library
    } else if l.ends_with(".harness") || l.ends_with(".prjhar") {
        DocKind::Harness
    } else {
        DocKind::Other
    }
}

/// Parse project text (any line ending, optional BOM).
pub fn parse_prjpcb(name: &str, text: &str) -> Project {
    let mut docs = Vec::new();
    let mut in_doc = false;
    for line in text.lines() {
        let line = line.trim().trim_start_matches('\u{feff}');
        if line.starts_with('[') {
            let sec = line.trim_matches(|c| c == '[' || c == ']');
            in_doc = sec.starts_with("Document")
                && sec[8..].chars().all(|c| c.is_ascii_digit())
                && sec.len() > 8;
            continue;
        }
        if in_doc {
            if let Some(p) = line.strip_prefix("DocumentPath=") {
                docs.push(ProjectDoc {
                    path: p.to_string(),
                    kind: kind_of(p),
                });
            }
        }
    }
    Project {
        name: name.to_string(),
        documents: docs,
    }
}

pub fn read_prjpcb(path: &std::path::Path) -> crate::Result<Project> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8(bytes.clone())
        .unwrap_or_else(|_| bytes.iter().map(|&b| b as char).collect());
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(parse_prjpcb(&name, &text))
}

/// Project parameters (`[ParameterN]` sections with `Name=` / `Value=` of the PrjPcb), in file order. They feed the
/// board's special strings (`.Name` / `=Name` texts) in outputs.
pub fn parse_parameters(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut cur: Option<(Option<String>, Option<String>)> = None;
    let flush = |cur: &mut Option<(Option<String>, Option<String>)>,
                 out: &mut Vec<(String, String)>| {
        if let Some((Some(n), v)) = cur.take() {
            out.push((n, v.unwrap_or_default()));
        }
    };
    for line in text.lines() {
        let l = line.trim_end_matches('\r');
        if l.starts_with('[') {
            flush(&mut cur, &mut out);
            let sec = l.trim_matches(|c| c == '[' || c == ']');
            if sec
                .strip_prefix("Parameter")
                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
            {
                cur = Some((None, None));
            }
            continue;
        }
        if let Some(c) = cur.as_mut() {
            if let Some(v) = l.strip_prefix("Name=") {
                c.0 = Some(v.to_string());
            } else if let Some(v) = l.strip_prefix("Value=") {
                c.1 = Some(v.to_string());
            }
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// One project variant (`[ProjectVariantN]` of the PrjPcb, R4): parts not fitted (`Kind=1`) and alternate parts
/// (`Kind=2`, designator → alternate part reference) by designator, plus the variant's parameter values
/// (`ParamVariationN` = `ParameterName=…|VariantValue=…` for the designator in `ParamDesignatorN`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProjectVariant {
    pub name: String,
    pub not_fitted: std::collections::BTreeSet<String>,
    pub alternate: std::collections::BTreeMap<String, String>,
    /// designator → parameter name → variant value
    pub params: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
}

/// Every project variant of PrjPcb text, in file order.
pub fn parse_variants(text: &str) -> Vec<ProjectVariant> {
    let mut out: Vec<ProjectVariant> = Vec::new();
    let mut in_var = false;
    // ParamVariationN / ParamDesignatorN pairs of the current section, joined when the section ends
    type Pending = std::collections::BTreeMap<String, (Option<(String, String)>, Option<String>)>;
    let mut pending: Pending = Pending::new();
    fn flush(v: Option<&mut ProjectVariant>, pending: &mut Pending) {
        if let Some(v) = v {
            for (_, (pv, des)) in std::mem::take(pending) {
                if let (Some((name, value)), Some(des)) = (pv, des) {
                    v.params.entry(des).or_default().insert(name, value);
                }
            }
        }
        pending.clear();
    }
    for line in text.lines() {
        let line = line.trim().trim_start_matches('\u{feff}');
        if line.starts_with('[') {
            let sec = line.trim_matches(|c| c == '[' || c == ']');
            flush(out.last_mut(), &mut pending);
            in_var =
                sec.starts_with("ProjectVariant") && sec[14..].chars().all(|c| c.is_ascii_digit());
            if in_var {
                out.push(ProjectVariant::default());
            }
            continue;
        }
        if !in_var {
            continue;
        }
        let Some(v) = out.last_mut() else { continue };
        if let Some(d) = line.strip_prefix("Description=") {
            v.name = d.to_string();
        } else if let Some((n, rest)) = line
            .strip_prefix("ParamVariation")
            .and_then(|r| r.split_once('='))
            .filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        {
            let props = crate::records::parse_props(rest.as_bytes());
            if let Some(name) = props.get("ParameterName") {
                pending.entry(n.to_string()).or_default().0 = Some((
                    name.to_string(),
                    props.get("VariantValue").unwrap_or("").to_string(),
                ));
            }
        } else if let Some((n, des)) = line
            .strip_prefix("ParamDesignator")
            .and_then(|r| r.split_once('='))
            .filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        {
            pending.entry(n.to_string()).or_default().1 = Some(des.to_string());
        } else if let Some(rest) = line
            .strip_prefix("Variation")
            .and_then(|r| r.split_once('='))
        {
            if !rest.0.chars().all(|c| c.is_ascii_digit()) || rest.0.is_empty() {
                continue;
            }
            let props = crate::records::parse_props(rest.1.as_bytes());
            let des = props.get("Designator").unwrap_or("").to_string();
            match props.get("Kind") {
                Some("1") => {
                    v.not_fitted.insert(des);
                }
                Some("2") => {
                    v.alternate
                        .insert(des, props.get("AlternatePart").unwrap_or("").to_string());
                }
                _ => {}
            }
        }
    }
    flush(out.last_mut(), &mut pending);
    out
}

/// Project text with one more `[DocumentN]` section (`DocumentPath=<doc>`, N = highest number + 1), inserted right after
/// the last document section (no document yet: after the `[Design]` section). The other lines stay byte for byte; a
/// file that would end with the new section gets one more after it ([`end_after_documents`]).
/// `Err` when the project already lists the document (paths compared without case, `/` = `\`).
pub fn add_document_text(text: &str, doc: &str) -> Result<String, String> {
    let norm = |s: &str| s.replace('/', "\\").to_ascii_lowercase();
    let eol = line_end(text);
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut max_n = 0u32;
    let mut in_doc = false;
    let mut last_doc_end: Option<usize> = None;
    let mut design_end: Option<usize> = None;
    let mut in_design = false;
    for (i, raw) in lines.iter().enumerate() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.starts_with('[') {
            if in_doc {
                last_doc_end = Some(i);
            }
            if in_design {
                design_end = Some(i);
            }
            let sec = line.trim_matches(|c| c == '[' || c == ']');
            in_design = sec.eq_ignore_ascii_case("Design");
            in_doc = false;
            if let Some(n) = sec.strip_prefix("Document") {
                if let Ok(n) = n.parse::<u32>() {
                    in_doc = true;
                    max_n = max_n.max(n);
                }
            }
            continue;
        }
        if in_doc {
            if let Some(p) = line.strip_prefix("DocumentPath=") {
                if norm(p) == norm(doc) {
                    return Err(format!("{doc} is already in the project"));
                }
            }
        }
    }
    if in_doc {
        last_doc_end = Some(lines.len());
    }
    if in_design {
        design_end = Some(lines.len());
    }
    let mut at = last_doc_end.or(design_end).unwrap_or(lines.len());
    // keep a blank separator line (if any) after the inserted section
    while at > 0 && lines[at - 1].trim().is_empty() {
        at -= 1;
    }
    let blank_between = lines.iter().any(|l| l.trim().is_empty());
    let n = max_n
        .checked_add(1)
        .ok_or("the project has no free document number")?;
    let mut out = lines[..at].concat();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push_str(eol);
    }
    if blank_between && !out.is_empty() {
        out.push_str(eol);
    }
    out.push_str(&format!("[Document{n}]{eol}DocumentPath={doc}{eol}"));
    out.push_str(&lines[at..].concat());
    Ok(end_after_documents(out))
}

/// The line ending of a project text: CR LF when the text has one, else LF.
fn line_end(text: &str) -> &'static str {
    if text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

/// What to append to project text whose last section is a `[DocumentN]` one: an empty `[ConfigurationN]` section
/// (`Name=` without a value; N = the first number the file does not use yet). `None` when another section comes last.
/// Measured: the reference tool leaves a schematic out of the compile, without a message, when its section is the last
/// one of the file, and a later board update removes the parts of that sheet; with this section at the end every sheet
/// is compiled. A board in the last section is not lost; the section is appended all the same (measured: harmless).
fn closing_section(text: &str) -> Option<String> {
    let mut last = "";
    let mut taken: Vec<u32> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.starts_with('[') {
            last = line.trim_matches(|c| c == '[' || c == ']');
            if numbered(last, "Configuration") {
                taken.extend(last["Configuration".len()..].parse::<u32>().ok());
            }
        }
    }
    if !numbered(last, "Document") {
        return None;
    }
    let n = (1..).find(|n| !taken.contains(n))?;
    let eol = line_end(text);
    let mut add = String::new();
    if !text.ends_with('\n') {
        add.push_str(eol);
    }
    // a file that separates its sections by blank lines gets one here too
    let blank_last = text.lines().last().is_some_and(|l| l.trim().is_empty());
    if !blank_last && text.lines().any(|l| l.trim().is_empty()) {
        add.push_str(eol);
    }
    add.push_str(&format!("[Configuration{n}]{eol}Name={eol}"));
    Some(add)
}

/// Project text that does not end with a document section: a `[ConfigurationN]` section is appended when it does
/// ([`closing_section`]), every byte before it stays. Any other text comes back as it is.
pub fn end_after_documents(mut text: String) -> String {
    if let Some(add) = closing_section(&text) {
        text.push_str(&add);
    }
    text
}

/// Project text with the `DocumentPath` of document `old` changed to `new` (Save As); the rest stays byte for byte.
/// `Err` when `old` is not listed or `new` already is (paths compared without case, `/` = `\`).
pub fn replace_document_text(text: &str, old: &str, new: &str) -> Result<String, String> {
    let norm = |s: &str| s.replace('/', "\\").to_ascii_lowercase();
    let mut in_doc = false;
    let mut hit: Option<(usize, usize)> = None; // byte range of the value
    let mut pos = 0usize;
    for line in text.split_inclusive('\n') {
        let t = line.trim_end_matches(['\r', '\n']);
        let tt = t.trim().trim_start_matches('\u{feff}');
        if tt.starts_with('[') {
            let sec = tt.trim_matches(|c| c == '[' || c == ']');
            in_doc = sec
                .strip_prefix("Document")
                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        } else if in_doc {
            if let Some(v) = tt.strip_prefix("DocumentPath=") {
                if norm(v) == norm(new) && norm(old) != norm(new) {
                    return Err(format!("{new} is already in the project"));
                }
                if norm(v) == norm(old) && hit.is_none() {
                    let start =
                        pos + line.find("DocumentPath=").unwrap_or(0) + "DocumentPath=".len();
                    hit = Some((start, start + v.len()));
                }
            }
        }
        pos += line.len();
    }
    let Some((a, b)) = hit else {
        return Err(format!("{old} is not in the project"));
    };
    Ok(format!("{}{new}{}", &text[..a], &text[b..]))
}

/// Rename a document in a project file on disk ([`replace_document_text`]); replaced atomically.
pub fn replace_document_file(prj: &std::path::Path, old: &str, new: &str) -> Result<(), String> {
    rewrite_project(prj, |t| replace_document_text(t, old, new))
}

/// Every change of a project file goes through here; a file that ends with a document section (projects written by
/// earlier versions) is repaired by it ([`end_after_documents`]).
fn rewrite_project(
    prj: &std::path::Path,
    f: impl FnOnce(&str) -> Result<String, String>,
) -> Result<(), String> {
    let bytes = std::fs::read(prj).map_err(|e| format!("{}: {e}", prj.display()))?;
    let latin1 = String::from_utf8(bytes.clone()).is_err();
    let text = String::from_utf8(bytes.clone())
        .unwrap_or_else(|_| bytes.iter().map(|&b| b as char).collect());
    let new = end_after_documents(f(&text)?);
    let out: Vec<u8> = if latin1 {
        new.chars().map(|c| c as u32 as u8).collect()
    } else {
        new.into_bytes()
    };
    let (tmp, mut file) = new_temp_beside(prj)?;
    let written = std::io::Write::write_all(&mut file, &out);
    drop(file);
    written
        .map_err(|e| format!("{}: {e}", tmp.display()))
        .and_then(|()| std::fs::rename(&tmp, prj).map_err(|e| format!("{}: {e}", prj.display())))
        .inspect_err(|_| {
            // our own file only: it was created above
            let _ = std::fs::remove_file(&tmp);
        })
}

/// A new, empty file beside `prj` to write its next content into: `<name>.PrjPcb.tmp`, or `<name>.PrjPcb.<n>.tmp`
/// when that name is taken. A file that is already there is never opened (Q-442 review); a folder of the name is an
/// error.
fn new_temp_beside(prj: &std::path::Path) -> Result<(std::path::PathBuf, std::fs::File), String> {
    let mut taken = String::new();
    for n in 1..=100 {
        let tmp = prj.with_extension(match n {
            1 => "PrjPcb.tmp".to_string(),
            n => format!("PrjPcb.{n}.tmp"),
        });
        if tmp.is_dir() {
            return Err(format!("{}: a folder has this name", tmp.display()));
        }
        match std::fs::File::create_new(&tmp) {
            Ok(f) => return Ok((tmp, f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                taken = format!("{}: {e}", tmp.display());
            }
            Err(e) => return Err(format!("{}: {e}", tmp.display())),
        }
    }
    Err(taken)
}

/// `(key, value)` lines of section `[name]` (first section of that name, case-insensitive), in file order.
pub fn section_keys(text: &str, name: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut inside = false;
    let mut seen = false;
    for raw in text.lines() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.starts_with('[') {
            if inside {
                break;
            }
            let sec = line.trim_matches(|c| c == '[' || c == ']');
            inside = !seen && sec.eq_ignore_ascii_case(name);
            seen |= inside;
            continue;
        }
        if inside {
            if let Some((k, v)) = line.split_once('=') {
                out.push((k.to_string(), v.to_string()));
            }
        }
    }
    out
}

/// The name of the `[DocumentN]` section whose `DocumentPath` is `doc` (paths compared without case, `/` = `\`).
pub fn document_section(text: &str, doc: &str) -> Option<String> {
    let norm = |s: &str| s.replace('/', "\\").to_ascii_lowercase();
    let mut sec: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.starts_with('[') {
            let n = line.trim_matches(|c| c == '[' || c == ']');
            sec = n
                .strip_prefix("Document")
                .is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()))
                .then(|| n.to_string());
        } else if let (Some(n), Some(p)) = (&sec, line.strip_prefix("DocumentPath=")) {
            if norm(p) == norm(doc) {
                return Some(n.clone());
            }
        }
    }
    None
}

/// Project text with section `[name]` edited: every key of `set` gets its value (in place where the key is, appended
/// at the end of the section otherwise), keys for which `drop` is true and that `set` does not name are removed; the
/// other lines stay byte for byte. A missing section is appended at the end of the file. The line ending is kept.
pub fn edit_section(
    text: &str,
    name: &str,
    drop: &dyn Fn(&str) -> bool,
    set: &[(String, String)],
) -> String {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + set.len() + 2);
    let mut done: Vec<bool> = vec![false; set.len()];
    let mut inside = false;
    let mut found = false;
    // index in `out` after the last key line of the section (where new keys go)
    let mut insert_at: Option<usize> = None;
    for raw in &lines {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.starts_with('[') {
            let sec = line.trim_matches(|c| c == '[' || c == ']');
            inside = !found && sec.eq_ignore_ascii_case(name);
            if inside {
                found = true;
                out.push(raw.to_string());
                insert_at = Some(out.len());
                continue;
            }
            out.push(raw.to_string());
            continue;
        }
        if inside {
            if let Some((k, _)) = line.split_once('=') {
                if let Some(j) = set.iter().position(|(sk, _)| sk.eq_ignore_ascii_case(k)) {
                    if !done[j] {
                        done[j] = true;
                        out.push(format!("{}={}", set[j].0, set[j].1));
                        insert_at = Some(out.len());
                    }
                    continue;
                }
                if drop(k) {
                    continue;
                }
                out.push(raw.to_string());
                insert_at = Some(out.len());
                continue;
            }
        }
        out.push(raw.to_string());
    }
    let rest: Vec<String> = set
        .iter()
        .zip(&done)
        .filter(|(_, d)| !**d)
        .map(|((k, v), _)| format!("{k}={v}"))
        .collect();
    match insert_at {
        Some(at) => {
            out.splice(at..at, rest);
        }
        None => {
            if lines.iter().any(|l| l.trim().is_empty())
                && out.last().is_some_and(|l| !l.trim().is_empty())
            {
                out.push(String::new());
            }
            out.push(format!("[{name}]"));
            out.extend(rest);
        }
    }
    let mut s = out.join(eol);
    s.push_str(eol);
    s
}

/// Is `name` the section name `<base><digits>` (case-insensitive base)?
fn numbered(name: &str, base: &str) -> bool {
    name.len() > base.len()
        && name.is_char_boundary(base.len())
        && name[..base.len()].eq_ignore_ascii_case(base)
        && name[base.len()..].chars().all(|c| c.is_ascii_digit())
}

/// Project text with the numbered sections `[<base>1]`, `[<base>2]` … replaced by `sections` (the keys of each, in
/// order): the old sections go, the new ones stand where the first old one stood – else after the last section of
/// one of `after` (numbered section bases, tried in order), else at the end of the file. A file that separates its
/// sections by blank lines gets one after each new section. The other lines stay byte for byte; the line ending is
/// kept. (QUEUE Q-054 phase 7: `[DiffPairSuffix<n>]` – in the three corpus projects after the `[Parameter<n>]`
/// sections, keys `Positive`, `Negative`.)
pub fn set_numbered_sections(
    text: &str,
    base: &str,
    after: &[&str],
    sections: &[Vec<(String, String)>],
) -> String {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let lines: Vec<&str> = text.lines().collect();
    let blank_between = lines.iter().any(|l| l.trim().is_empty());
    let section_of = |raw: &str| -> Option<String> {
        let line = raw.trim().trim_start_matches('\u{feff}');
        line.starts_with('[')
            .then(|| line.trim_matches(|c| c == '[' || c == ']').to_string())
    };
    // lines without the old sections; where the first old section stood
    let mut kept: Vec<&str> = Vec::with_capacity(lines.len());
    let mut at: Option<usize> = None;
    let mut dropping = false;
    for raw in &lines {
        if let Some(sec) = section_of(raw) {
            dropping = numbered(&sec, base);
            if dropping && at.is_none() {
                at = Some(kept.len());
            }
        }
        if !dropping {
            kept.push(raw);
        }
    }
    if at.is_none() {
        // after the last section of the first base of `after` the file has
        for b in after {
            let mut end: Option<usize> = None;
            let mut inside = false;
            for (i, raw) in kept.iter().enumerate() {
                if let Some(sec) = section_of(raw) {
                    if inside {
                        end = Some(i);
                    }
                    inside = numbered(&sec, b);
                }
            }
            if inside {
                end = Some(kept.len());
            }
            if end.is_some() {
                at = end;
                break;
            }
        }
    }
    let at = at.unwrap_or(kept.len());
    let mut new: Vec<String> = Vec::new();
    for (n, keys) in sections.iter().enumerate() {
        new.push(format!("[{base}{}]", n + 1));
        for (k, v) in keys {
            new.push(format!("{k}={v}"));
        }
        if blank_between {
            new.push(String::new());
        }
    }
    let mut out: Vec<String> = kept[..at].iter().map(|l| l.to_string()).collect();
    // appended to a file whose last section has no blank line after it
    if !new.is_empty()
        && blank_between
        && at == kept.len()
        && out.last().is_some_and(|l| !l.trim().is_empty())
    {
        out.push(String::new());
    }
    out.extend(new);
    out.extend(kept[at..].iter().map(|l| l.to_string()));
    while blank_between && out.len() > 1 && out[out.len() - 1].is_empty() && at == kept.len() {
        out.pop();
    }
    let mut s = out.join(eol);
    s.push_str(eol);
    s
}

/// Rewrite a project file on disk with `f` (latin-1 files stay latin-1); replaced atomically (temp + rename).
pub fn rewrite_project_file(
    prj: &std::path::Path,
    f: impl FnOnce(&str) -> Result<String, String>,
) -> Result<(), String> {
    rewrite_project(prj, f)
}

/// Q-353 (D2 d): the bytes of a template `.PrjPcb` for a project named `new_stem`. Only the `[Design]` values
/// `OutputPath` / `LogFolderPath` that are exactly `Project Outputs for <old_stem>` / `Project Logs for <old_stem>`
/// change; every other byte stays (UTF-8 BOM, line ends, unrelated lines). A file with a BOM or with non-ASCII UTF-8
/// stays UTF-8; any other file is Latin-1 (the reference tool's plain files) – a new name holding a character Latin-1
/// cannot hold is refused before anything is written.
pub fn retarget_prjpcb(bytes: &[u8], old_stem: &str, new_stem: &str) -> Result<Vec<u8>, String> {
    let (bom, body) = match bytes.strip_prefix(b"\xEF\xBB\xBF") {
        Some(b) => (true, b),
        None => (false, bytes),
    };
    let utf8 = match std::str::from_utf8(body) {
        Ok(s) if bom || !s.is_ascii() => Some(s),
        _ => None,
    };
    let text: String = match utf8 {
        Some(s) => s.to_string(),
        None => body.iter().map(|&b| b as char).collect(),
    };
    let keys = [
        ("OutputPath", "Project Outputs for "),
        ("LogFolderPath", "Project Logs for "),
    ];
    let mut out = String::with_capacity(text.len() + 2 * new_stem.len());
    let mut in_design = false;
    for line in text.split_inclusive('\n') {
        let content = line.trim_end_matches(['\r', '\n']);
        let end = &line[content.len()..];
        let t = content.trim();
        if t.starts_with('[') && t.ends_with(']') {
            in_design = t[1..t.len() - 1].trim().eq_ignore_ascii_case("Design");
            out.push_str(line);
            continue;
        }
        let hit = in_design
            .then(|| content.split_once('='))
            .flatten()
            .and_then(|(k, v)| {
                keys.iter()
                    .find(|(key, prefix)| {
                        k.trim().eq_ignore_ascii_case(key)
                            && v.strip_prefix(prefix) == Some(old_stem)
                    })
                    .map(|(_, prefix)| (k, prefix))
            });
        match hit {
            Some((k, prefix)) => {
                out.push_str(k);
                out.push('=');
                out.push_str(prefix);
                out.push_str(new_stem);
                out.push_str(end);
            }
            None => out.push_str(line),
        }
    }
    if utf8.is_some() {
        let mut v = Vec::with_capacity(out.len() + 3);
        if bom {
            v.extend_from_slice(b"\xEF\xBB\xBF");
        }
        v.extend_from_slice(out.as_bytes());
        return Ok(v);
    }
    out.chars()
        .map(|c| {
            u8::try_from(u32::from(c)).map_err(|_| {
                format!(
                    "The name {new_stem} holds {c}, which the template project file (Latin-1) cannot hold – use another name"
                )
            })
        })
        .collect()
}

/// The sheet a project file on disk ends with: the `DocumentPath` of its last section when that is a `[DocumentN]`
/// one naming a schematic – the sheet the reference tool leaves out (see [`closing_section`]). `None` for every other
/// file; an error (path and reason) when the file cannot be read.
pub fn last_sheet_file(prj: &std::path::Path) -> Result<Option<String>, String> {
    let bytes = std::fs::read(prj).map_err(|e| format!("{}: {e}", prj.display()))?;
    let text = String::from_utf8(bytes)
        .unwrap_or_else(|e| e.as_bytes().iter().map(|&b| b as char).collect());
    let mut last = None;
    let mut in_doc = false;
    for raw in text.lines() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.starts_with('[') {
            in_doc = numbered(line.trim_matches(|c| c == '[' || c == ']'), "Document");
            last = None;
        } else if let Some(p) = line.strip_prefix("DocumentPath=").filter(|_| in_doc) {
            last = Some(p.to_string());
        }
    }
    Ok(last.filter(|p| kind_of(p) == DocKind::Schematic))
}

/// [`end_after_documents`] for the bytes of a project file in either encoding (what is appended is ASCII).
pub fn end_after_documents_bytes(mut bytes: Vec<u8>) -> Vec<u8> {
    if let Some(add) = closing_section(&String::from_utf8_lossy(&bytes)) {
        bytes.extend_from_slice(add.as_bytes());
    }
    bytes
}

/// Add a document to a project file on disk ([`add_document_text`]); the file is replaced atomically (temp + rename).
pub fn add_document_file(prj: &std::path::Path, doc: &str) -> Result<(), String> {
    rewrite_project(prj, |t| add_document_text(t, doc))
}

#[cfg(test)]
mod parameter_tests {
    use super::*;
    #[test]
    fn project_parameters_in_file_order() {
        let t = "[Design]\r\nVersion=1.0\r\n[Parameter1]\r\nName=Rev\r\nValue=B\r\n[Parameter2]\r\nName=Owner\r\nValue=\r\n[ParameterSet]\r\nName=X\r\n[Parameter10]\r\nName=Long\r\nValue=a=b\r\n";
        assert_eq!(
            super::parse_parameters(t),
            vec![
                ("Rev".to_string(), "B".to_string()),
                ("Owner".to_string(), String::new()),
                ("Long".to_string(), "a=b".to_string())
            ]
        );
    }

    #[test]
    fn add_document_after_the_last_document_section() {
        let t = "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Top.SchDoc\r\n[Document2]\r\nDocumentPath=A.PcbDoc\r\n[Parameter1]\r\nName=R\r\nValue=B\r\n";
        let n = add_document_text(t, "Sheet1.SchDoc").unwrap();
        assert_eq!(n, "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Top.SchDoc\r\n[Document2]\r\nDocumentPath=A.PcbDoc\r\n[Document3]\r\nDocumentPath=Sheet1.SchDoc\r\n[Parameter1]\r\nName=R\r\nValue=B\r\n");
        let p = parse_prjpcb("X", &n);
        assert_eq!(p.documents.len(), 3);
        assert_eq!(p.documents[2].kind, DocKind::Schematic);
        assert!(add_document_text(&n, "sheet1.schdoc").is_err());
    }

    #[test]
    fn add_document_to_an_empty_project_with_blank_lines() {
        let t = "[Design]\r\nVersion=1.0\r\n\r\n[Configuration1]\r\nName=Default\r\n";
        let n = add_document_text(t, "..\\Other\\PCB1.PcbDoc").unwrap();
        assert_eq!(n, "[Design]\r\nVersion=1.0\r\n\r\n[Document1]\r\nDocumentPath=..\\Other\\PCB1.PcbDoc\r\n\r\n[Configuration1]\r\nName=Default\r\n");
        let n2 = add_document_text("[Design]\nVersion=1.0\n", "A.SchDoc").unwrap();
        assert_eq!(
            n2,
            "[Design]\nVersion=1.0\n[Document1]\nDocumentPath=A.SchDoc\n[Configuration1]\nName=\n"
        );
    }

    #[test]
    fn a_project_never_ends_with_a_document_section() {
        let end = |t: &str| end_after_documents(t.to_string());
        let doc = "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=A.SchDoc\r\n";
        let closed = format!("{doc}[Configuration1]\r\nName=\r\n");
        assert_eq!(end(doc), closed);
        // already closed, by this or any other section, or without a document: unchanged
        assert_eq!(end(&closed), closed);
        for t in [
            format!("{doc}[Parameter1]\r\nName=R\r\nValue=B\r\n"),
            format!("{doc}\r\n[Annotate]\r\nSortOrder=3"),
            "[Design]\r\nVersion=1.0\r\n".to_string(),
            "[DocumentSet]\r\nX=1\r\n".to_string(),
            String::new(),
        ] {
            assert_eq!(end(&t), t);
        }
        // the second document goes before the closing section, which stays the only one
        assert_eq!(
            add_document_text(&closed, "B.PcbDoc").unwrap(),
            format!("{doc}[Document2]\r\nDocumentPath=B.PcbDoc\r\n[Configuration1]\r\nName=\r\n")
        );
        // a configuration before the documents keeps its number
        let early = "[configuration1]\nName=Default\n[Document1]\nDocumentPath=A.SchDoc\n";
        assert_eq!(end(early), format!("{early}[Configuration2]\nName=\n"));
        // no line ending at the end; blank lines between the sections, with and without one at the end
        assert_eq!(
            end(doc.trim_end()),
            closed,
            "a last line without its line ending gets it"
        );
        let blank = "\u{feff}[Design]\nVersion=1.0\n\n[Document1]\nDocumentPath=A.SchDoc\n";
        let want = format!("{blank}\n[Configuration1]\nName=\n");
        assert_eq!(end(blank), want);
        assert_eq!(end(&format!("{blank}\n")), want);
    }

    #[test]
    fn adding_a_document_keeps_every_other_byte() {
        // mixed line endings, trailing blanks, no line ending at the end
        let (a, b) = (
            "[Design]\r\nVersion=1.0 \n[Document1]\r\nDocumentPath=A.SchDoc\n",
            "[Parameter1]\nName=R\r\nValue=B",
        );
        assert_eq!(
            add_document_text(&format!("{a}{b}"), "B.SchDoc").unwrap(),
            format!("{a}[Document2]\r\nDocumentPath=B.SchDoc\r\n{b}")
        );
    }

    #[test]
    fn a_project_without_a_free_document_number_is_refused() {
        let t = "[Document4294967295]\nDocumentPath=A.SchDoc\n[Configuration4294967295]\nName=\n";
        assert!(add_document_text(t, "B.SchDoc").is_err());
        assert_eq!(end_after_documents(t.to_string()), t);
    }

    /// Q-442 review: files that already have the names of the temporary file keep their content, whatever changes the
    /// project; nothing of ours is left behind, and a failed write names the path.
    #[test]
    fn a_file_with_the_name_of_the_temporary_file_is_kept() {
        let dir = std::env::temp_dir().join(format!("tr_prj_tmp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prj = dir.join("P.PrjPcb");
        std::fs::write(&prj, "[Design]\r\nVersion=1.0\r\n").unwrap();
        let mine = ["P.PrjPcb.tmp", "P.PrjPcb.2.tmp"];
        for f in mine {
            std::fs::write(dir.join(f), f).unwrap();
        }
        add_document_file(&prj, "A.SchDoc").unwrap();
        replace_document_file(&prj, "A.SchDoc", "B.SchDoc").unwrap();
        rewrite_project_file(&prj, |t| Ok(t.replace("1.0", "2.0"))).unwrap();
        assert_eq!(
            std::fs::read_to_string(&prj).unwrap(),
            "[Design]\r\nVersion=2.0\r\n[Document1]\r\nDocumentPath=B.SchDoc\r\n[Configuration1]\r\nName=\r\n"
        );
        let names = || {
            let mut v: Vec<String> = std::fs::read_dir(&dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        };
        assert_eq!(names(), ["P.PrjPcb", "P.PrjPcb.2.tmp", "P.PrjPcb.tmp"]);
        for f in mine {
            assert_eq!(std::fs::read_to_string(dir.join(f)).unwrap(), f);
        }
        // every name taken: refused, the project stays
        for n in 3..=100 {
            std::fs::write(dir.join(format!("P.PrjPcb.{n}.tmp")), "x").unwrap();
        }
        let before = std::fs::read(&prj).unwrap();
        let e = add_document_file(&prj, "C.SchDoc").unwrap_err();
        assert!(e.contains("P.PrjPcb.100.tmp"), "{e}");
        assert_eq!(std::fs::read(&prj).unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_change_of_a_project_file_repairs_its_end() {
        let dir = std::env::temp_dir().join(format!("tr_prj_end_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let prj = dir.join("P.PrjPcb");
        let read = || std::fs::read(&prj).unwrap();
        // Latin-1 file of an earlier version (\xE9 is not UTF-8)
        let old = b"[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Caf\xE9.SchDoc\r\n[Document2]\r\nDocumentPath=B.PcbDoc\r\n";
        let tail = b"[Configuration1]\r\nName=\r\n";
        std::fs::write(&prj, old).unwrap();
        rewrite_project_file(&prj, |t| Ok(t.to_string())).unwrap();
        assert_eq!(read(), [&old[..], tail].concat());
        std::fs::write(&prj, old).unwrap();
        replace_document_file(&prj, "B.PcbDoc", "C.PcbDoc").unwrap();
        let renamed: Vec<u8> = old
            .iter()
            .map(|&c| if c == b'B' { b'C' } else { c })
            .collect();
        assert_eq!(read(), [&renamed[..], tail].concat());
        add_document_file(&prj, "D.SchDoc").unwrap();
        assert_eq!(
            read(),
            [
                &renamed[..],
                b"[Document3]\r\nDocumentPath=D.SchDoc\r\n",
                tail
            ]
            .concat()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_document_path_keeps_the_rest() {
        let t = "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Top.SchDoc\r\nAnnotationEnabled=1\r\n[Document2]\r\nDocumentPath=Child.SchDoc\r\n";
        let n = replace_document_text(t, "child.schdoc", "Sub\\Child2.SchDoc").unwrap();
        assert_eq!(n, "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Top.SchDoc\r\nAnnotationEnabled=1\r\n[Document2]\r\nDocumentPath=Sub\\Child2.SchDoc\r\n");
        assert!(replace_document_text(t, "Nope.SchDoc", "X.SchDoc").is_err());
        assert!(replace_document_text(t, "Child.SchDoc", "Top.SchDoc").is_err());
    }

    #[test]
    fn sections_are_read_and_edited_in_place() {
        let t = "[Design]\r\nVersion=1.0\r\n\r\n[Document1]\r\nDocumentPath=Top.SchDoc\r\nAnnotationEnabled=1\r\nAnnotateOrder=0\r\n\r\n[Annotate]\r\nSortOrder=3\r\nMatchParameter1=Comment\r\nMatchStrictly1=1\r\nMatchParameter2=Library Reference\r\nMatchStrictly2=1\r\nPhysicalNamingFormat=$Component_$RoomName\r\n";
        assert_eq!(
            document_section(t, "top.schdoc").as_deref(),
            Some("Document1")
        );
        assert_eq!(document_section(t, "Other.SchDoc"), None);
        let k = section_keys(t, "Annotate");
        assert_eq!(k[0], ("SortOrder".to_string(), "3".to_string()));
        assert_eq!(k.len(), 6);
        let is_match = |k: &str| k.starts_with("MatchParameter") || k.starts_with("MatchStrictly");
        let n = edit_section(
            t,
            "Annotate",
            &is_match,
            &[
                ("SortOrder".into(), "0".into()),
                ("MatchParameter1".into(), "Value".into()),
                ("MatchStrictly1".into(), "0".into()),
            ],
        );
        assert!(n.ends_with("[Annotate]\r\nSortOrder=0\r\nMatchParameter1=Value\r\nMatchStrictly1=0\r\nPhysicalNamingFormat=$Component_$RoomName\r\n"), "{n}");
        assert!(n.starts_with("[Design]\r\nVersion=1.0\r\n\r\n[Document1]\r\n"));
        // a missing section is appended; a missing key goes to the end of its section
        let m = edit_section(
            "[Design]\nVersion=1.0\n[Document1]\nDocumentPath=A.SchDoc\n",
            "Annotate",
            &|_| false,
            &[("SortOrder".into(), "1".into())],
        );
        assert_eq!(
            m,
            "[Design]\nVersion=1.0\n[Document1]\nDocumentPath=A.SchDoc\n[Annotate]\nSortOrder=1\n"
        );
        let d = edit_section(
            &m,
            "Document1",
            &|_| false,
            &[("AnnotateOrder".into(), "0".into())],
        );
        assert_eq!(d, "[Design]\nVersion=1.0\n[Document1]\nDocumentPath=A.SchDoc\nAnnotateOrder=0\n[Annotate]\nSortOrder=1\n");
    }

    #[test]
    fn numbered_sections_are_replaced_where_they_stood_or_put_after_their_neighbours() {
        let pair = |p: &str, n: &str| {
            vec![
                ("Positive".to_string(), p.to_string()),
                ("Negative".to_string(), n.to_string()),
            ]
        };
        // none yet: after the last [Parameter<n>] section; blank lines between sections are kept up
        let t = "[Design]\r\nVersion=1.0\r\n\r\n[Parameter1]\r\nName=R\r\nValue=B\r\n\r\n[Configuration1]\r\nName=Default\r\n";
        let n = set_numbered_sections(
            t,
            "DiffPairSuffix",
            &["Parameter", "Document"],
            &[pair("_H", "_L")],
        );
        assert_eq!(n, "[Design]\r\nVersion=1.0\r\n\r\n[Parameter1]\r\nName=R\r\nValue=B\r\n\r\n[DiffPairSuffix1]\r\nPositive=_H\r\nNegative=_L\r\n\r\n[Configuration1]\r\nName=Default\r\n");
        // replaced in place, renumbered from 1
        let two = set_numbered_sections(
            &n,
            "DiffPairSuffix",
            &["Parameter"],
            &[pair("_A", "_B"), pair("_H", "_L")],
        );
        assert_eq!(two, "[Design]\r\nVersion=1.0\r\n\r\n[Parameter1]\r\nName=R\r\nValue=B\r\n\r\n[DiffPairSuffix1]\r\nPositive=_A\r\nNegative=_B\r\n\r\n[DiffPairSuffix2]\r\nPositive=_H\r\nNegative=_L\r\n\r\n[Configuration1]\r\nName=Default\r\n");
        // all removed: the file is what it was
        assert_eq!(
            set_numbered_sections(&two, "DiffPairSuffix", &["Parameter"], &[]),
            t
        );
        // no neighbour, no blank lines: at the end
        let m = set_numbered_sections(
            "[Design]\nVersion=1.0\n",
            "DiffPairSuffix",
            &["Parameter"],
            &[pair("_H", "_L")],
        );
        assert_eq!(
            m,
            "[Design]\nVersion=1.0\n[DiffPairSuffix1]\nPositive=_H\nNegative=_L\n"
        );
        // [ParameterSet] is no [Parameter<n>]
        let k = set_numbered_sections(
            "[ParameterSet]\nA=1\n[Document1]\nDocumentPath=A.SchDoc\n[Other]\nB=2\n",
            "DiffPairSuffix",
            &["Parameter", "Document"],
            &[pair("_H", "_L")],
        );
        assert_eq!(k, "[ParameterSet]\nA=1\n[Document1]\nDocumentPath=A.SchDoc\n[DiffPairSuffix1]\nPositive=_H\nNegative=_L\n[Other]\nB=2\n");
    }

    /// Q-353 (D2 d): only the two `[Design]` paths of the old stem change; BOM, line ends, Latin-1 bytes and every
    /// other line stay; a name Latin-1 cannot hold is refused for a plain file and kept for a UTF-8 + BOM file.
    #[test]
    fn retarget_keeps_bom_latin1_and_line_ends() {
        let mut latin: Vec<u8> = b"[Design]\r\nVersion=1.0\r\nOutputPath=Project Outputs for Tmpl\r\nLogFolderPath=Project Logs for Tmpl\nComment=caf".to_vec();
        latin.push(0xE9);
        latin.extend_from_slice(b"\r\nOther=Project Outputs for Tmpl\r\n[Document1]\r\nOutputPath=Project Outputs for Tmpl\r\n");
        let out = retarget_prjpcb(&latin, "Tmpl", "Gamma").unwrap();
        let mut want: Vec<u8> = b"[Design]\r\nVersion=1.0\r\nOutputPath=Project Outputs for Gamma\r\nLogFolderPath=Project Logs for Gamma\nComment=caf".to_vec();
        want.push(0xE9);
        want.extend_from_slice(b"\r\nOther=Project Outputs for Tmpl\r\n[Document1]\r\nOutputPath=Project Outputs for Tmpl\r\n");
        assert_eq!(
            out, want,
            "only the [Design] paths, the Latin-1 byte and the line ends kept"
        );
        // a Latin-1 representable new name is written as one Latin-1 byte (plain ASCII file = Latin-1)
        let ascii = b"[Design]\nOutputPath=Project Outputs for Tmpl\n";
        let e = retarget_prjpcb(ascii, "Tmpl", "Caf\u{e9}").unwrap();
        assert_eq!(
            e,
            b"[Design]\nOutputPath=Project Outputs for Caf\xE9\n".to_vec()
        );
        // a name Latin-1 cannot hold: refused, nothing produced
        let err = retarget_prjpcb(&latin, "Tmpl", "\u{416}uk").unwrap_err();
        assert!(err.contains("Latin-1"), "{err}");
        // UTF-8 with BOM stays UTF-8 with BOM and takes any name
        let bom = "\u{feff}[Design]\r\nOutputPath=Project Outputs for Tmpl\r\nTitle=\u{416}\r\n";
        let out = retarget_prjpcb(bom.as_bytes(), "Tmpl", "\u{416}uk").unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "\u{feff}[Design]\r\nOutputPath=Project Outputs for \u{416}uk\r\nTitle=\u{416}\r\n"
        );
        // empty paths (every corpus file, reviews/Q-353.keys.md) stay empty
        let empty = b"[Design]\r\nOutputPath=\r\nLogFolderPath=\r\n";
        assert_eq!(
            retarget_prjpcb(empty, "Tmpl", "Gamma").unwrap(),
            empty.to_vec()
        );
    }

    /// Q-353: the writer is a no-op for the same name – byte-identical output for every encoding (differential check).
    #[test]
    fn retarget_same_name_no_description_is_byte_identical() {
        let mut latin: Vec<u8> =
            b"[Design]\r\nOutputPath=Project Outputs for T\xE9st\r\nX=".to_vec();
        latin.extend_from_slice(&[0xA0, 0xFF, b'\n']);
        let samples: Vec<Vec<u8>> = vec![
            latin,
            b"[Design]\nOutputPath=Project Outputs for A\nLogFolderPath=Project Logs for A"
                .to_vec(),
            "\u{feff}[design]\r\n outputpath=Project Outputs for A\r\n"
                .as_bytes()
                .to_vec(),
            "[Design]\r\nTitle=\u{416}\r\n".as_bytes().to_vec(),
            Vec::new(),
        ];
        for (i, s) in samples.iter().enumerate() {
            for stem in ["T\u{e9}st", "A"] {
                assert_eq!(
                    &retarget_prjpcb(s, stem, stem).unwrap(),
                    s,
                    "sample {i} stem {stem}"
                );
            }
        }
    }
}
