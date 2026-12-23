//! Mechanical checks of docs/CODE_GUIDELINES.md that need no extra tool:
//! G5 (every crate uses the shared lint table), G21 (crate dependency direction) and G23 (source file size ceilings).
//! Reads only the files of this workspace, no network, no new dependency (manifests are scanned line by line).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Crates on the UI side of G21; every other workspace crate is an engine crate.
const UI_SIDE: &[&str] = &["tr-ui", "tr-render", "tr-mcp", "tracetium"];

/// G23: a source file may have at most this many lines unless it is listed in [`CEILINGS`].
const MAX_LINES: usize = 3000;

/// G23: files that were already over [`MAX_LINES`] when the rule started (measured at c5fac12, line counts rounded up
/// to the next 100). A ceiling may only be lowered, never raised: split the file into modules instead.
/// The two files G22 names as the main conflict source get headroom: `ui_driver.rs` still receives new step kinds and
/// the lines that call the script modules, lib.rs the wiring of new windows.
const CEILINGS: &[(&str, usize)] = &[
    ("crates/tracetium/src/ui_driver.rs", 28000), // 26 037 lines measured after the module split; dispatch lines, steps (G22)
    ("crates/tr-ui/src/lib.rs", 26000), // 25 382 lines measured; wiring of new windows (G22)
    ("crates/tr-mcp/src/session.rs", 7900),
    ("crates/tr-io-refeda/src/pcbwrite.rs", 7100),
    ("crates/tr-route/src/tune.rs", 4700),
    ("crates/tr-route/src/diffpair.rs", 4500),
    ("crates/tr-geom/src/pour.rs", 4200),
    ("crates/tr-ui/tests/app/ui.rs", 4100),
    ("crates/tr-mcp/src/client.rs", 3900),
    ("crates/tr-geom/src/model.rs", 3800),
    ("crates/tr-io-kicad/src/pcb_write.rs", 3700),
    ("crates/tr-route/tests/it/diffpair.rs", 3600),
    ("crates/tr-io-refeda/src/pcbdoc.rs", 3300),
    ("crates/tr-model/src/board.rs", 3200),
    ("crates/tr-ui/src/rules_editor.rs", 3100),
];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the workspace root exists: this test lives in crates/tracetium")
}

/// (crate name, manifest text) of every member under `crates/`.
fn crate_manifests(root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let dir = std::fs::read_dir(root.join("crates")).expect("crates/ is readable");
    for entry in dir.flatten() {
        let manifest = entry.path().join("Cargo.toml");
        if let Ok(text) = std::fs::read_to_string(&manifest) {
            let name = package_name(&text)
                .unwrap_or_else(|| panic!("no package name in {}", manifest.display()));
            out.push((name, text));
        }
    }
    out.sort();
    out
}

/// Table header of a manifest line (`[dependencies]` → `dependencies`), `None` for other lines.
fn header(line: &str) -> Option<&str> {
    let t = line.trim();
    (t.starts_with('[') && t.ends_with(']'))
        .then(|| t.trim_matches(|c| c == '[' || c == ']').trim())
}

fn package_name(manifest: &str) -> Option<String> {
    let mut table = "";
    for line in manifest.lines() {
        if let Some(h) = header(line) {
            table = h;
        } else if table == "package" {
            if let Some(v) = line.trim().strip_prefix("name") {
                let v = v.trim_start();
                if let Some(v) = v.strip_prefix('=') {
                    return Some(v.trim().trim_matches('"').to_string());
                }
            }
        }
    }
    None
}

/// G5: the manifest opts into `[workspace.lints]` (`[lints]` + `workspace = true`, or the top-level dotted / inline forms).
fn uses_workspace_lints(manifest: &str) -> bool {
    let compact = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let mut table = String::new();
    for line in manifest.lines() {
        let line = line.split('#').next().unwrap_or("");
        if let Some(h) = header(line) {
            table = h.to_string();
            continue;
        }
        let c = compact(line);
        if (table == "lints" && c == "workspace=true")
            || table.is_empty() && (c == "lints.workspace=true" || c == "lints={workspace=true}")
        {
            return true;
        }
    }
    false
}

/// Every dependency name of a manifest: normal, dev, build and target-specific tables, including
/// `[dependencies.<name>]` headers.
fn dependencies(manifest: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_deps = false;
    for line in manifest.lines() {
        let line = line.split('#').next().unwrap_or("");
        if let Some(h) = header(line) {
            let last = h.rsplit('.').next().unwrap_or(h);
            in_deps = last.ends_with("dependencies");
            if !in_deps {
                // `[dependencies.foo]` / `[target.'cfg(x)'.dev-dependencies.foo]`
                if let Some((before, name)) = h.rsplit_once('.') {
                    if before.ends_with("dependencies") {
                        out.push(name.trim_matches('"').to_string());
                    }
                }
            }
            continue;
        }
        if in_deps {
            let key = line.split('=').next().unwrap_or("").trim();
            let key = key.split('.').next().unwrap_or("").trim().trim_matches('"');
            if !key.is_empty() && line.contains('=') {
                out.push(key.to_string());
            }
        }
    }
    out
}

/// G21 violations of one crate: engine crates never depend on UI-side crates or on egui / eframe; tr-model depends on
/// no other workspace crate.
fn direction_violations(name: &str, manifest: &str, members: &[String]) -> Vec<String> {
    let mut v = Vec::new();
    let engine = !UI_SIDE.contains(&name);
    for dep in dependencies(manifest) {
        let ui_dep =
            UI_SIDE.contains(&dep.as_str()) || dep.starts_with("egui") || dep.starts_with("eframe");
        if engine && ui_dep {
            v.push(format!("{name} (engine crate) depends on {dep}"));
        }
        if name == "tr-model" && dep != name && members.contains(&dep) {
            v.push(format!("tr-model depends on workspace crate {dep}"));
        }
    }
    v
}

/// G23 violations for (path, line count) pairs against [`MAX_LINES`] and a ceiling list.
fn size_violations(files: &[(String, usize)], ceilings: &[(&str, usize)]) -> Vec<String> {
    let ceil: BTreeMap<&str, usize> = ceilings.iter().copied().collect();
    let mut v = Vec::new();
    for (path, lines) in files {
        match ceil.get(path.as_str()) {
            Some(&max) if *lines > max => v.push(format!(
                "{path}: {lines} lines > its ceiling {max} – move code into a module, never raise the ceiling"
            )),
            None if *lines > MAX_LINES => v.push(format!(
                "{path}: {lines} lines > {MAX_LINES} – split it into modules (G23)"
            )),
            _ => {}
        }
    }
    v
}

/// Every `.rs` file under `crates/` with its line count, path relative to the workspace root with `/` separators.
fn rust_files(root: &Path) -> Vec<(String, usize)> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, usize)>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            let fname = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                if fname != "target" && !fname.starts_with('.') {
                    walk(&p, root, out);
                }
            } else if fname.ends_with(".rs") {
                if let Ok(text) = std::fs::read_to_string(&p) {
                    let rel = p
                        .strip_prefix(root)
                        .unwrap_or(&p)
                        .to_string_lossy()
                        .replace('\\', "/");
                    out.push((rel, text.lines().count()));
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(&root.join("crates"), root, &mut out);
    out.sort();
    out
}

#[test]
fn every_crate_uses_the_shared_lint_table() {
    let root = workspace_root();
    let manifests = crate_manifests(&root);
    assert!(
        manifests.len() >= 20,
        "found only {} crate manifests",
        manifests.len()
    );
    let missing: Vec<_> = manifests
        .iter()
        .filter(|(_, m)| !uses_workspace_lints(m))
        .map(|(n, _)| n.clone())
        .collect();
    assert!(
        missing.is_empty(),
        "G5: add `[lints]` + `workspace = true` to: {missing:?}"
    );
    let ws = std::fs::read_to_string(root.join("Cargo.toml")).expect("workspace manifest");
    assert!(
        ws.contains("[workspace.lints.rust]") && ws.contains("unsafe_code = \"deny\""),
        "G6: workspace denies unsafe_code"
    );
}

#[test]
fn engine_crates_never_depend_on_the_ui_side() {
    let root = workspace_root();
    let manifests = crate_manifests(&root);
    let members: Vec<String> = manifests.iter().map(|(n, _)| n.clone()).collect();
    let v: Vec<String> = manifests
        .iter()
        .flat_map(|(n, m)| direction_violations(n, m, &members))
        .collect();
    assert!(v.is_empty(), "G21 violations:\n{}", v.join("\n"));
}

#[test]
fn no_source_file_grows_past_its_size_ceiling() {
    let files = rust_files(&workspace_root());
    assert!(files.len() > 100, "found only {} source files", files.len());
    let v = size_violations(&files, CEILINGS);
    assert!(v.is_empty(), "G23 violations:\n{}", v.join("\n"));
}

#[test]
fn a_manifest_without_the_lint_table_is_caught() {
    let base = "[package]\nname = \"tr-x\"\n\n[dependencies]\nserde = \"1\"\n";
    assert!(!uses_workspace_lints(base));
    assert!(!uses_workspace_lints(&format!(
        "{base}\n[lints]\n# workspace = true\n"
    )));
    assert!(!uses_workspace_lints(&format!(
        "{base}\n[lints.rust]\nworkspace = true\n"
    )));
    assert!(uses_workspace_lints(&format!(
        "{base}\n[lints]\nworkspace = true\n"
    )));
    // a dotted key at top level is the crate's lint table; inside [package] it would be `package.lints`
    assert!(uses_workspace_lints(
        "lints.workspace = true\n[package]\nname = \"a\"\n"
    ));
    assert!(!uses_workspace_lints(
        "[package]\nname = \"a\"\nlints.workspace = true\n"
    ));
    assert!(uses_workspace_lints(
        "lints = { workspace = true }\n[package]\nname = \"a\"\n"
    ));
    assert_eq!(package_name(base).as_deref(), Some("tr-x"));
}

#[test]
fn a_forbidden_dependency_edge_is_caught() {
    let members: Vec<String> = ["tr-model", "tr-geom", "tr-ui"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let engine_on_ui = "[package]\nname = \"tr-geom\"\n[dependencies]\ntr-model = { workspace = true }\ntr-ui = { path = \"../tr-ui\" }\n";
    assert_eq!(
        direction_violations("tr-geom", engine_on_ui, &members).len(),
        1
    );
    let egui_by_target =
        "[package]\nname = \"tr-geom\"\n[target.'cfg(windows)'.dependencies]\negui = \"0.36\"\n";
    assert_eq!(
        direction_violations("tr-geom", egui_by_target, &members).len(),
        1
    );
    let dotted = "[package]\nname = \"tr-geom\"\n[dev-dependencies.tr-ui]\npath = \"../tr-ui\"\n";
    assert_eq!(direction_violations("tr-geom", dotted, &members).len(), 1);
    let model_on_geom = "[package]\nname = \"tr-model\"\n[dependencies]\nserde = { workspace = true }\ntr-geom.workspace = true\n";
    assert_eq!(
        direction_violations("tr-model", model_on_geom, &members),
        vec!["tr-model depends on workspace crate tr-geom"]
    );
    let ui_on_engine = "[package]\nname = \"tr-ui\"\n[dependencies]\negui = \"0.36\"\ntr-geom = { path = \"../tr-geom\" }\n";
    assert!(direction_violations("tr-ui", ui_on_engine, &members).is_empty());
}

#[test]
fn an_oversized_or_grown_file_is_caught() {
    let ceilings = [("crates/a/src/big.rs", 5000)];
    let ok = [
        ("crates/a/src/big.rs".to_string(), 5000),
        ("crates/a/src/small.rs".to_string(), MAX_LINES),
    ];
    assert!(size_violations(&ok, &ceilings).is_empty());
    let grown = [("crates/a/src/big.rs".to_string(), 5001)];
    assert_eq!(size_violations(&grown, &ceilings).len(), 1);
    let new_big = [("crates/a/src/new.rs".to_string(), MAX_LINES + 1)];
    assert_eq!(size_violations(&new_big, &ceilings).len(), 1);
}
