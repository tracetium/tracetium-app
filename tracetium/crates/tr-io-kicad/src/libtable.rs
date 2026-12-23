//! Library tables: the files `sym-lib-table` and `fp-lib-table` beside a project file.
//!
//! A table names the libraries a project uses: one `(lib (name …)(type …)(uri …)(options …)(descr …))` list per
//! library. The uri may hold variables in two spellings, `${NAME}` and `$(NAME)` (both seen in files shipped with
//! the other program); `KIPRJMOD` is the project's own folder, every other name comes from the environment.
//! The tables are only read – this crate never writes them.

use crate::sexpr::Doc;
use std::path::{Path, PathBuf};

/// Which of the two tables a row comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibKind {
    Symbols,
    Footprints,
}

impl LibKind {
    /// The table's file name beside the project file.
    pub fn file_name(self) -> &'static str {
        match self {
            LibKind::Symbols => "sym-lib-table",
            LibKind::Footprints => "fp-lib-table",
        }
    }
    /// The name of the table's root list.
    pub fn root(self) -> &'static str {
        match self {
            LibKind::Symbols => "sym_lib_table",
            LibKind::Footprints => "fp_lib_table",
        }
    }
    /// `symbols` / `footprints` (for a row's caption).
    pub fn word(self) -> &'static str {
        match self {
            LibKind::Symbols => "symbols",
            LibKind::Footprints => "footprints",
        }
    }
}

/// Where a row's uri points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// Every variable had a value: the path, and whether a file or folder is there.
    Path { path: PathBuf, exists: bool },
    /// These variables have no value here (the other program defines them itself).
    Unset(Vec<String>),
}

/// One library of a table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibRow {
    pub kind: LibKind,
    pub name: String,
    /// `KiCad`, `Legacy`, … as written.
    pub lib_type: String,
    /// The uri as written (variables not replaced).
    pub uri: String,
    pub options: String,
    pub descr: String,
    /// The row carries the word `disabled` / `hidden`.
    pub disabled: bool,
    pub hidden: bool,
    pub place: Place,
}

impl LibRow {
    /// `name (symbols)` – the caption of the row in a project tree.
    pub fn caption(&self) -> String {
        format!("{} ({})", self.name, self.kind.word())
    }
    /// Is the library's file / folder there?
    pub fn found(&self) -> bool {
        matches!(self.place, Place::Path { exists: true, .. })
    }
    /// One sentence about where the row points (hover text).
    pub fn place_text(&self) -> String {
        match &self.place {
            Place::Path { path, exists: true } => path.display().to_string(),
            Place::Path {
                path,
                exists: false,
            } => format!("not found: {}", path.display()),
            Place::Unset(names) => format!(
                "{} – not set here: {}",
                self.uri,
                names
                    .iter()
                    .map(|n| format!("${{{n}}}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

/// Replace the variables of `uri`. `KIPRJMOD` is `project_dir`; every other name is asked from `env`.
/// Err = the names without a value (each once, in the order met). A `$` that starts no variable stays as it is.
pub fn expand(
    uri: &str,
    project_dir: &Path,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<String, Vec<String>> {
    let mut out = String::with_capacity(uri.len());
    let mut unset: Vec<String> = Vec::new();
    let mut rest = uri;
    while let Some(i) = rest.find('$') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let close = match after.chars().next() {
            Some('{') => Some('}'),
            Some('(') => Some(')'),
            _ => None,
        };
        let end = close.and_then(|c| after.find(c));
        match end {
            Some(e) if e > 1 => {
                let name = &after[1..e];
                if name == "KIPRJMOD" {
                    out.push_str(&project_dir.to_string_lossy());
                } else if let Some(v) = env(name) {
                    out.push_str(&v);
                } else if !unset.iter().any(|n| n == name) {
                    unset.push(name.to_string());
                }
                rest = &after[e + 1..];
            }
            _ => {
                out.push('$');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    if unset.is_empty() {
        Ok(out)
    } else {
        Err(unset)
    }
}

/// Read a table's text. `kind` says which root list is expected; a file with another root is an error.
pub fn read_table(
    kind: LibKind,
    text: String,
    project_dir: &Path,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<LibRow>, String> {
    let doc = Doc::parse(text).map_err(|e| e.to_string())?;
    let src = doc.src();
    let root = doc.root().ok_or("empty file")?;
    if !root.is(src, kind.root()) {
        return Err(format!(
            "not a {} file (first list: {})",
            kind.file_name(),
            root.head(src).unwrap_or("?")
        ));
    }
    let mut rows = Vec::new();
    for lib in root.children(src, "lib") {
        let get = |n: &str| lib.prop(src, n).map(|c| c.into_owned()).unwrap_or_default();
        // the spelling of these two marks is not confirmed by a shipped file: a list of its own and a bare word
        // are both taken
        let word = |w: &str| lib.child(src, w).is_some() || lib.has_flag(src, w);
        let uri = get("uri");
        let place = match expand(&uri, project_dir, env) {
            Ok(p) => {
                let p: PathBuf = if cfg!(windows) {
                    PathBuf::from(p.replace('/', "\\"))
                } else {
                    PathBuf::from(p)
                };
                // a uri without a folder is taken beside the project file
                let path = if p.is_relative() {
                    project_dir.join(p)
                } else {
                    p
                };
                Place::Path {
                    exists: path.exists(),
                    path,
                }
            }
            Err(names) => Place::Unset(names),
        };
        rows.push(LibRow {
            kind,
            name: get("name"),
            lib_type: get("type"),
            uri,
            options: get("options"),
            descr: get("descr"),
            disabled: word("disabled"),
            hidden: word("hidden"),
            place,
        });
    }
    Ok(rows)
}

/// The library tables of a project folder.
#[derive(Debug, Default)]
pub struct Tables {
    /// Symbol libraries first, then footprint libraries, each in the order of its file.
    pub rows: Vec<LibRow>,
    /// A table that is there but could not be read: file name + reason.
    pub errors: Vec<(String, String)>,
}

/// Read `sym-lib-table` and `fp-lib-table` of `project_dir` (a missing table is no error: the project then uses
/// only the libraries of the other program's own installation). Variables come from the process environment.
pub fn read_project_tables(project_dir: &Path) -> Tables {
    // Q-207: `${KIPRJMOD}` is replaced by this folder and a relative result is then joined to it – a relative
    // project folder was joined twice and every library of the table came out as "file not found"
    let absolute = std::path::absolute(project_dir).unwrap_or_else(|_| project_dir.to_path_buf());
    let project_dir = absolute.as_path();
    let env = |n: &str| std::env::var(n).ok();
    let mut t = Tables::default();
    for kind in [LibKind::Symbols, LibKind::Footprints] {
        let path = project_dir.join(kind.file_name());
        if !path.is_file() {
            continue;
        }
        let r = std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|b| String::from_utf8(b).map_err(|_| "not UTF-8 text".to_string()))
            .and_then(|s| read_table(kind, s, project_dir, &env));
        match r {
            Ok(rows) => t.rows.extend(rows),
            Err(e) => t.errors.push((kind.file_name().to_string(), e)),
        }
    }
    t
}

/// Files of the other program that belong to the project `stem` in `project_dir` without being documents here:
/// the custom design rules `<stem>.kicad_dru` and every drawing-sheet file `*.kicad_wks`; sorted by name.
pub fn other_files(project_dir: &Path, stem: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    let dru = format!("{stem}.kicad_dru");
    if project_dir.join(&dru).is_file() {
        v.push(dru);
    }
    if let Ok(rd) = std::fs::read_dir(project_dir) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.to_ascii_lowercase().ends_with(".kicad_wks") && e.path().is_file() {
                v.push(n);
            }
        }
    }
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn both_variable_spellings_and_the_project_folder() {
        let d = Path::new("/p/q");
        assert_eq!(
            expand("${KIPRJMOD}/a.kicad_sym", d, &no_env).unwrap(),
            "/p/q/a.kicad_sym"
        );
        assert_eq!(
            expand("$(KIPRJMOD)/lib.pretty", d, &no_env).unwrap(),
            "/p/q/lib.pretty"
        );
        let env = |n: &str| (n == "KICAD6_FOOTPRINT_DIR").then(|| "/usr/fp".to_string());
        assert_eq!(
            expand("${KICAD6_FOOTPRINT_DIR}/R.pretty", d, &env).unwrap(),
            "/usr/fp/R.pretty"
        );
        // names without a value are listed once each; text that only looks like a variable stays
        assert_eq!(
            expand("${A}/$(B)/${A}/x", d, &no_env).unwrap_err(),
            vec!["A".to_string(), "B".to_string()]
        );
        assert_eq!(expand("cost$/a${", d, &no_env).unwrap(), "cost$/a${");
        assert_eq!(expand("a${}b", d, &no_env).unwrap(), "a${}b");
    }

    #[test]
    fn rows_of_a_table_in_file_order() {
        let dir = std::env::temp_dir().join(format!("tr_kicad_libtable_{}", std::process::id()));
        let _ = std::fs::create_dir_all(dir.join("fp.pretty"));
        std::fs::write(
            dir.join("parts.kicad_sym"),
            "(kicad_symbol_lib (version 20220914))",
        )
        .unwrap();
        let text = "(sym_lib_table\n  (version 7)\n  (lib (name \"parts\")(type \"KiCad\")(uri \"${KIPRJMOD}/parts.kicad_sym\")(options \"\")(descr \"own \\\"parts\\\"\"))\n  (lib (name \"gone\")(type \"KiCad\")(uri \"${KIPRJMOD}/gone.kicad_sym\")(options \"\")(descr \"\")(disabled))\n  (lib (name \"std\")(type \"Legacy\")(uri \"${KICAD7_SYMBOL_DIR}/Device.lib\")(options \"\")(descr \"\")(hidden))\n  (lib (name \"bare\")(type \"KiCad\")(uri \"parts.kicad_sym\")(options \"\")(descr \"\"))\n)\n";
        let rows = read_table(LibKind::Symbols, text.to_string(), &dir, &no_env).unwrap();
        assert_eq!(
            rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["parts", "gone", "std", "bare"]
        );
        assert!(rows[0].found() && !rows[0].disabled && !rows[0].hidden);
        assert_eq!(rows[0].descr, "own \"parts\"");
        assert_eq!(rows[0].caption(), "parts (symbols)");
        assert_eq!(rows[0].uri, "${KIPRJMOD}/parts.kicad_sym");
        assert!(!rows[1].found() && rows[1].disabled);
        assert!(
            rows[1].place_text().starts_with("not found: "),
            "{}",
            rows[1].place_text()
        );
        assert_eq!(
            rows[2].place,
            Place::Unset(vec!["KICAD7_SYMBOL_DIR".to_string()])
        );
        assert!(rows[2].hidden && rows[2].lib_type == "Legacy");
        assert!(rows[2]
            .place_text()
            .ends_with("not set here: ${KICAD7_SYMBOL_DIR}"));
        assert!(
            rows[3].found(),
            "a uri without a folder lies beside the project file"
        );
        // the other table's root is refused; so is text that is no list
        let e = read_table(LibKind::Footprints, text.to_string(), &dir, &no_env).unwrap_err();
        assert!(e.contains("not a fp-lib-table file"), "{e}");
        assert!(read_table(
            LibKind::Symbols,
            "(sym_lib_table".to_string(),
            &dir,
            &no_env
        )
        .is_err());

        std::fs::write(dir.join("sym-lib-table"), text).unwrap();
        std::fs::write(
            dir.join("fp-lib-table"),
            "(fp_lib_table\n  (lib (name fp)(type KiCad)(uri \"$(KIPRJMOD)/fp.pretty\")(options \"\")(descr \"\"))\n)\n",
        )
        .unwrap();
        std::fs::write(dir.join("demo.kicad_dru"), "(version 1)\n").unwrap();
        std::fs::write(dir.join("frame.kicad_wks"), "(kicad_wks)\n").unwrap();
        let t = read_project_tables(&dir);
        assert!(t.errors.is_empty(), "{:?}", t.errors);
        assert_eq!(t.rows.len(), 5);
        assert_eq!(t.rows[4].caption(), "fp (footprints)");
        assert!(t.rows[4].found());
        assert_eq!(
            other_files(&dir, "demo"),
            ["demo.kicad_dru", "frame.kicad_wks"]
        );
        assert_eq!(other_files(&dir, "other"), ["frame.kicad_wks"]);
        // a table that does not parse is reported, the other one still reads
        std::fs::write(dir.join("sym-lib-table"), "(sym_lib_table (lib").unwrap();
        let t = read_project_tables(&dir);
        assert_eq!(t.errors.len(), 1);
        assert_eq!(t.errors[0].0, "sym-lib-table");
        assert_eq!(t.rows.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Removes its (relative) folder also when the test fails.
    struct Gone(PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Q-207 (rust.yml 44567886095: "0 of 1 parts (symbols)"): a project folder given RELATIVE to the working
    /// directory – `${KIPRJMOD}/parts.kicad_sym` was expanded to a relative path and joined to the folder a second
    /// time, so a library that lies beside the project was "file not found".
    #[test]
    fn a_relative_project_folder_finds_its_libraries() {
        let dir = PathBuf::from(format!("q207-libtable-rel-{}", std::process::id()));
        let _gone = Gone(dir.clone());
        std::fs::create_dir_all(dir.join("fp.pretty")).unwrap();
        assert!(dir.is_relative());
        std::fs::write(dir.join("parts.kicad_sym"), "(kicad_symbol_lib)").unwrap();
        std::fs::write(
            dir.join("sym-lib-table"),
            "(sym_lib_table\n  (lib (name \"parts\")(type \"KiCad\")(uri \"${KIPRJMOD}/parts.kicad_sym\")(options \"\")(descr \"\"))\n  (lib (name \"bare\")(type \"KiCad\")(uri \"parts.kicad_sym\")(options \"\")(descr \"\"))\n)\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("fp-lib-table"),
            "(fp_lib_table\n  (lib (name fp)(type KiCad)(uri \"$(KIPRJMOD)/fp.pretty\")(options \"\")(descr \"\"))\n)\n",
        )
        .unwrap();
        let t = read_project_tables(&dir);
        assert!(t.errors.is_empty(), "{:?}", t.errors);
        assert_eq!(t.rows.len(), 3);
        let here = std::path::absolute(&dir).unwrap();
        for (r, file) in t
            .rows
            .iter()
            .zip(["parts.kicad_sym", "parts.kicad_sym", "fp.pretty"])
        {
            assert!(r.found(), "{} not found: {:?}", r.name, r.place);
            assert_eq!(
                r.place,
                Place::Path {
                    path: here.join(file),
                    exists: true
                }
            );
        }
    }
}
