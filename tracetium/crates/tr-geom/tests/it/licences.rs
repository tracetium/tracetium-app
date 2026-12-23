//! Licence gate as an ordinary test (lane rule: MIT / Apache-2.0 / BSD / Zlib / ISC /
//! MPL-2.0 / Unicode only). `cargo deny check licenses` (deny.toml) stays the reference
//! check, but it is not installed in every container – this test reads
//! `cargo metadata` and evaluates every package's SPDX expression against the same
//! allow list, so `cargo test` alone refuses a dependency with another licence.
//! (Subprocess in a test only – library code spawns none.)

use std::process::Command;

/// Same list as deny.toml `[licenses] allow`.
const ALLOW: &[&str] = &[
    "MIT",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "Zlib",
    "ISC",
    "MPL-2.0",
    "Unicode-3.0",
    "Unicode-DFS-2016",
];

fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '(' | ')' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                out.push(c.to_string());
            }
            // legacy crates.io form "MIT/Apache-2.0" means OR
            '/' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                out.push("OR".into());
            }
            c if c.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Recursive-descent SPDX evaluation: `expr = term (OR term)*`, `term = factor (AND
/// factor)*`, `factor = '(' expr ')' | id [WITH id]`. Returns whether the expression
/// can be satisfied with allowed licences only. A `WITH` exception only adds
/// permissions, so `X WITH Y` is allowed when either the full form or `X` is listed.
struct Eval<'a> {
    t: &'a [String],
    i: usize,
}

impl Eval<'_> {
    fn peek(&self) -> Option<&str> {
        self.t.get(self.i).map(|s| s.as_str())
    }
    fn expr(&mut self) -> Result<bool, String> {
        let mut v = self.term()?;
        while self.peek() == Some("OR") {
            self.i += 1;
            let r = self.term()?;
            v = v || r;
        }
        Ok(v)
    }
    fn term(&mut self) -> Result<bool, String> {
        let mut v = self.factor()?;
        while self.peek() == Some("AND") {
            self.i += 1;
            let r = self.factor()?;
            v = v && r;
        }
        Ok(v)
    }
    fn factor(&mut self) -> Result<bool, String> {
        match self.peek() {
            Some("(") => {
                self.i += 1;
                let v = self.expr()?;
                if self.peek() != Some(")") {
                    return Err("missing )".into());
                }
                self.i += 1;
                Ok(v)
            }
            Some(id) if id != ")" && id != "OR" && id != "AND" && id != "WITH" => {
                let id = id.trim_end_matches('+').to_string();
                self.i += 1;
                if self.peek() == Some("WITH") {
                    self.i += 1;
                    let exc = self.peek().ok_or("WITH without exception")?.to_string();
                    self.i += 1;
                    let full = format!("{id} WITH {exc}");
                    Ok(ALLOW.contains(&full.as_str()) || ALLOW.contains(&id.as_str()))
                } else {
                    Ok(ALLOW.contains(&id.as_str()))
                }
            }
            other => Err(format!("unexpected token {other:?}")),
        }
    }
}

fn allowed(expr: &str) -> Result<bool, String> {
    let t = tokens(expr);
    if t.is_empty() {
        return Err("empty expression".into());
    }
    let mut e = Eval { t: &t, i: 0 };
    let v = e.expr()?;
    if e.i != t.len() {
        return Err(format!("trailing tokens in {expr:?}"));
    }
    Ok(v)
}

#[test]
fn spdx_evaluation() {
    assert_eq!(allowed("MIT OR Apache-2.0"), Ok(true));
    assert_eq!(allowed("MIT/Apache-2.0"), Ok(true));
    assert_eq!(allowed("(MIT OR Apache-2.0) AND Unicode-3.0"), Ok(true));
    assert_eq!(
        allowed("Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT"),
        Ok(true)
    );
    assert_eq!(allowed("GPL-3.0-only"), Ok(false));
    assert_eq!(allowed("MIT AND GPL-2.0-or-later"), Ok(false));
    assert_eq!(allowed("GPL-3.0 OR MIT"), Ok(true));
    assert_eq!(allowed("AGPL-3.0-or-later"), Ok(false));
    assert_eq!(allowed("LGPL-2.1-or-later"), Ok(false));
    assert!(allowed("(MIT").is_err());
}

fn metadata() -> serde_json::Value {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let run = |offline: bool| {
        let mut c = Command::new(&cargo);
        c.args([
            "metadata",
            "--format-version",
            "1",
            "--all-features",
            "--manifest-path",
            manifest,
        ]);
        if offline {
            c.arg("--offline");
        }
        c.output()
    };
    let out = match run(true) {
        Ok(o) if o.status.success() => o,
        _ => run(false).expect("cargo metadata runs"),
    };
    assert!(
        out.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).expect("cargo metadata json")
}

#[test]
fn every_dependency_has_an_allowed_licence() {
    let m = metadata();
    let ws: Vec<&str> = m["workspace_members"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    let all = m["packages"].as_array().expect("packages");
    // In the main workspace `cargo metadata` lists every member's dependencies; this crate's rule covers only its own
    // dependency closure (the workspace as a whole is checked by `cargo deny`).
    let root = all
        .iter()
        .find(|p| p["name"] == "tr-geom" && p["source"].is_null())
        .and_then(|p| p["id"].as_str())
        .expect("tr-geom in metadata");
    let nodes = m["resolve"]["nodes"].as_array().expect("resolve nodes");
    let mut seen = std::collections::BTreeSet::new();
    let mut todo = vec![root.to_string()];
    while let Some(id) = todo.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        if let Some(n) = nodes.iter().find(|n| n["id"] == id.as_str()) {
            for d in n["dependencies"].as_array().into_iter().flatten() {
                if let Some(d) = d.as_str() {
                    todo.push(d.to_string());
                }
            }
        }
    }
    let pkgs: Vec<&serde_json::Value> = all
        .iter()
        .filter(|p| seen.contains(p["id"].as_str().unwrap_or("")))
        .collect();
    let mut bad = Vec::new();
    let mut checked = 0;
    for p in pkgs {
        let id = p["id"].as_str().unwrap_or("");
        let name = p["name"].as_str().unwrap_or("?");
        let ver = p["version"].as_str().unwrap_or("?");
        let is_ws = ws.contains(&id);
        let local = p["source"].is_null(); // path dependency (tr-model) or this crate
        match p["license"].as_str() {
            Some(l) => match allowed(l) {
                Ok(true) => checked += 1,
                Ok(false) => bad.push(format!("{name} {ver}: {l}")),
                Err(e) => bad.push(format!("{name} {ver}: unparsable {l:?} ({e})")),
            },
            // own / in-repo path crates: the repository licence (MIT OR Apache-2.0) applies
            None if is_ws || local => {}
            None => bad.push(format!("{name} {ver}: no SPDX licence field")),
        }
    }
    println!(
        "LICENCES: {checked} registry packages checked, {} not allowed",
        bad.len()
    );
    assert!(
        bad.is_empty(),
        "licences not allowed by the lane rule:\n{}",
        bad.join("\n")
    );
    assert!(checked > 0, "no registry packages found – metadata wrong?");
}
