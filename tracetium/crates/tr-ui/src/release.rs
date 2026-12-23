//! Project › Release… (R4, R20261103T0407): a manufacturing package built locally from the project sources – nothing
//! is uploaded anywhere (private data stays on disk). Spec = the legacy prototype W30 (our own code): sources + outputs +
//! `manifest.json` (project, revision, variant, engine version, SHA-256 of every file, check summaries) and a
//! deterministic `<project>_<rev>.zip` (sorted names, fixed timestamps) so the same inputs give the same package hash.

use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn sha256_hex(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// A revision usable in a folder / file name: letters, digits, `.`, `-`, `_` only.
pub fn valid_revision(rev: &str) -> bool {
    !rev.is_empty()
        && rev.len() <= 32
        && rev
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// Every regular file under `dir`, as (relative path with `/`, absolute path), sorted by the relative path.
pub fn files_under(dir: &Path) -> Vec<(String, PathBuf)> {
    fn walk(base: &Path, d: &Path, out: &mut Vec<(String, PathBuf)>) {
        let Ok(rd) = std::fs::read_dir(d) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else if p.is_file() {
                let rel = p
                    .strip_prefix(base)
                    .unwrap_or(&p)
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push((rel, p));
            }
        }
    }
    let mut v = Vec::new();
    walk(dir, dir, &mut v);
    v.sort();
    v
}

fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// `manifest.json` of the package folder `dir` (every file except the manifest itself, sorted).
pub fn manifest(
    dir: &Path,
    project: &str,
    revision: &str,
    variant: &str,
    version: &str,
    checks: &[(String, usize)],
) -> String {
    let mut s = String::from("{\n");
    s += &format!("  \"project\": {},\n", json_str(project));
    s += &format!("  \"revision\": {},\n", json_str(revision));
    s += &format!("  \"variant\": {},\n", json_str(variant));
    s += &format!(
        "  \"engine\": {},\n",
        json_str(&format!("Tracetium {version}"))
    );
    s += "  \"checks\": {";
    s += &checks
        .iter()
        .map(|(k, n)| format!("{}: {n}", json_str(k)))
        .collect::<Vec<_>>()
        .join(", ");
    s += "},\n  \"files\": [\n";
    let files: Vec<String> = files_under(dir)
        .into_iter()
        .filter(|(r, _)| r != "manifest.json")
        .map(|(r, p)| {
            let b = std::fs::read(&p).unwrap_or_default();
            format!(
                "    {{\"path\": {}, \"bytes\": {}, \"sha256\": \"{}\"}}",
                json_str(&r),
                b.len(),
                sha256_hex(&b)
            )
        })
        .collect();
    s += &files.join(",\n");
    s += "\n  ]\n}\n";
    s
}

/// Deterministic zip of `dir` (entries sorted, fixed 1980-01-01 timestamps, deflate) under the folder name `root`.
pub fn zip_dir(dir: &Path, root: &str, out: &Path) -> Result<(), String> {
    let f = std::fs::File::create(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut z = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default())
        .unix_permissions(0o644);
    for (rel, p) in files_under(dir) {
        let b = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        z.start_file(format!("{root}/{rel}"), opts)
            .map_err(|e| e.to_string())?;
        z.write_all(&b).map_err(|e| e.to_string())?;
    }
    z.finish().map_err(|e| e.to_string())?;
    Ok(())
}
