//! Opening a project from user input: File › Open Project… (native dialog or the path field), File › Recent Projects,
//! drag & drop onto the window and `tracetium <file>` all end in [`resolve`].
//!
//! Accepted input: a `.PrjPcb` file, a folder (its single `.PrjPcb`, or a choice when it holds several), or a project
//! document (`.SchDoc`, `.PcbDoc`, libraries, OutJob) – then the project in the same or the parent folder that lists it
//! opens with that document. Whitespace and surrounding quotes are removed (Windows "Copy as path" adds quotes).
//! Native KiCad projects (QUEUE Q-094): a `.kicad_pro` opens as a project; a `.kicad_sch` / `.kicad_pcb` opens the
//! `<stem>.kicad_pro` beside it with that document, a sheet without one opens alone; a folder without a `.PrjPcb`
//! but with KiCad project files opens its single `.kicad_pro` (or offers the choice).
//! Errors are sentences for the user, never raw operating-system error codes.
use std::path::{Path, PathBuf};

/// What an input resolves to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    /// Open this project file; `doc` = file name of a document to open as a tab afterwards.
    Project { file: PathBuf, doc: Option<String> },
    /// A folder with several project files – the user picks one.
    Choose(Vec<PathBuf>),
}

/// File extensions (lower case) that the native open dialog offers.
pub const DIALOG_EXTENSIONS: &[&str] = &[
    "PrjPcb",
    "PrjMbd",
    "TrMbd",
    "SchDoc",
    "PcbDoc",
    "kicad_pro",
    "kicad_sch",
    "kicad_pcb",
];

/// Trim whitespace and surrounding quotes (`"…"`, `'…'`, also several layers). `None` when nothing is left.
pub fn clean_input(s: &str) -> Option<String> {
    let mut t = s.trim();
    loop {
        let b = t.as_bytes();
        if b.len() >= 2
            && ((b[0] == b'"' && b[b.len() - 1] == b'"')
                || (b[0] == b'\'' && b[b.len() - 1] == b'\''))
        {
            t = t[1..t.len() - 1].trim();
        } else if b.len() == 1 && (b[0] == b'"' || b[0] == b'\'') {
            t = "";
        } else {
            break;
        }
    }
    let t = t.strip_prefix("file://").unwrap_or(t);
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

/// A readable sentence for an I/O error on `path` (no "os error N").
pub fn readable_io_error(e: &std::io::Error, path: &Path) -> String {
    use std::io::ErrorKind as K;
    let p = path.display();
    match e.kind() {
        K::NotFound => format!("Not found: {p}"),
        K::PermissionDenied => format!("Access denied: {p}"),
        K::InvalidFilename | K::InvalidInput => format!("Not a valid path: {p}"),
        _ => format!("Cannot open {p}: {}", strip_os_error(&e.to_string())),
    }
}

/// Remove a trailing " (os error N)" from an error text.
pub fn strip_os_error(s: &str) -> String {
    match s.rfind(" (os error ") {
        Some(i) if s.ends_with(')') => s[..i].to_string(),
        _ => s.to_string(),
    }
}

fn ext_lower(p: &Path) -> String {
    p.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Project files (`*.PrjPcb`, any case) directly inside `dir`, sorted by name.
pub fn projects_in(dir: &Path) -> Vec<PathBuf> {
    files_with_ext(dir, "prjpcb")
}

/// KiCad project files (`*.kicad_pro`) directly inside `dir`, sorted by name.
pub fn kicad_projects_in(dir: &Path) -> Vec<PathBuf> {
    files_with_ext(dir, "kicad_pro")
}

fn files_with_ext(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.is_file() && ext_lower(p) == ext)
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|p| p.file_name().map(|n| n.to_ascii_lowercase()));
    v
}

/// Does the project file list a document with this file name (`DocumentPath=…\name`, case-insensitive)?
fn project_lists(prj: &Path, file_name: &str) -> bool {
    let Ok(bytes) = std::fs::read(prj) else {
        return false;
    };
    let text = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
    let name = file_name.to_ascii_lowercase();
    text.lines().any(|l| {
        let l = l.trim();
        l.starts_with("documentpath=")
            && l["documentpath=".len()..]
                .rsplit(['\\', '/'])
                .next()
                .is_some_and(|n| n == name)
    })
}

/// Resolve user input to a project to open.
pub fn resolve(input: &str) -> Result<Resolved, String> {
    let Some(s) = clean_input(input) else {
        return Err(
            "Enter the path of a project file (.PrjPcb, .kicad_pro) or of its folder.".into(),
        );
    };
    resolve_path(Path::new(&s))
}

/// Resolve a path (already cleaned) to a project to open.
pub fn resolve_path(path: &Path) -> Result<Resolved, String> {
    let meta = std::fs::metadata(path).map_err(|e| readable_io_error(&e, path))?;
    if meta.is_dir() {
        let mut v = projects_in(path);
        if v.is_empty() {
            v = kicad_projects_in(path);
        }
        return match v.len() {
            0 => Err(format!(
                "No project file (.PrjPcb or .kicad_pro) in the folder {}",
                path.display()
            )),
            1 => Ok(Resolved::Project {
                file: v.into_iter().next().unwrap(),
                doc: None,
            }),
            _ => Ok(Resolved::Choose(v)),
        };
    }
    match ext_lower(path).as_str() {
        "prjpcb" => Ok(Resolved::Project {
            file: path.to_path_buf(),
            doc: None,
        }),
        "kicad_pro" => Ok(Resolved::Project {
            file: path.to_path_buf(),
            doc: None,
        }),
        "kicad_sch" | "kicad_pcb" => {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_string();
            // the project file of the same name beside it; a sheet without one opens alone
            Ok(Resolved::Project {
                file: crate::kicad::project_beside(path).unwrap_or_else(|| path.to_path_buf()),
                doc: Some(name),
            })
        }
        // Q-215 ph2 (spec §7b.4): the original multi-board format is not read – an assembly of our format replaces it
        "prjmbd" => Err(format!(
            "{} is a multi-board project of the original format, which is not read. Create an assembly: File › New › Multi-board Assembly….",
            path.display()
        )),
        "schdoc" | "pcbdoc" | "schlib" | "pcblib" | "intlib" | "outjob" | "harness" => {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_string();
            let mut dirs = Vec::new();
            if let Some(d) = path.parent() {
                dirs.push(d.to_path_buf());
                if let Some(up) = d.parent() {
                    dirs.push(up.to_path_buf());
                }
            }
            for d in dirs {
                if let Some(p) = projects_in(&d).into_iter().find(|p| project_lists(p, &name)) {
                    return Ok(Resolved::Project {
                        file: p,
                        doc: Some(name),
                    });
                }
            }
            Err(format!(
                "{name} is not listed in a project file (.PrjPcb) in its folder – open the project instead."
            ))
        }
        _ => Err(format!(
            "Not a project file: {} – choose a .PrjPcb or .kicad_pro file or its folder.",
            path.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_and_whitespace_are_removed() {
        assert_eq!(
            clean_input("  \"C:\\a b\\X.PrjPcb\"  ").as_deref(),
            Some("C:\\a b\\X.PrjPcb")
        );
        assert_eq!(
            clean_input("'/tmp/x.PrjPcb'").as_deref(),
            Some("/tmp/x.PrjPcb")
        );
        assert_eq!(clean_input(" \" \" "), None);
        assert_eq!(clean_input(""), None);
        assert_eq!(clean_input("\""), None);
        assert_eq!(
            clean_input("file:///tmp/x.PrjPcb").as_deref(),
            Some("/tmp/x.PrjPcb")
        );
    }

    #[test]
    fn empty_input_is_a_sentence() {
        let e = resolve("   ").unwrap_err();
        assert!(e.starts_with("Enter the path"), "{e}");
    }

    #[test]
    fn missing_path_has_no_os_error_code() {
        let e = resolve("\"/definitely/not/here/X.PrjPcb\"").unwrap_err();
        assert!(e.starts_with("Not found: /definitely"), "{e}");
        assert!(!e.contains("os error"), "{e}");
    }

    #[test]
    fn strip_os_error_text() {
        assert_eq!(
            strip_os_error("Access is denied. (os error 5)"),
            "Access is denied."
        );
        assert_eq!(strip_os_error("plain"), "plain");
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tr-open-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn folder_with_one_project_and_with_several() {
        let d = tmp("folder");
        std::fs::write(d.join("A.PrjPcb"), "[Design]\r\n").unwrap();
        std::fs::write(d.join("notes.txt"), "x").unwrap();
        assert_eq!(
            resolve(d.to_str().unwrap()).unwrap(),
            Resolved::Project {
                file: d.join("A.PrjPcb"),
                doc: None
            }
        );
        std::fs::write(d.join("b.prjpcb"), "[Design]\r\n").unwrap();
        assert_eq!(
            resolve(&format!("\"{}\"", d.display())).unwrap(),
            Resolved::Choose(vec![d.join("A.PrjPcb"), d.join("b.prjpcb")])
        );
        let empty = tmp("empty");
        assert!(resolve(empty.to_str().unwrap())
            .unwrap_err()
            .starts_with("No project file"));
    }

    #[test]
    fn document_opens_its_project() {
        let d = tmp("doc");
        std::fs::create_dir_all(d.join("Sheets")).unwrap();
        std::fs::write(
            d.join("P.PrjPcb"),
            "[Document1]\r\nDocumentPath=Sheets\\Main.SchDoc\r\n",
        )
        .unwrap();
        std::fs::write(d.join("Sheets").join("Main.SchDoc"), "x").unwrap();
        std::fs::write(d.join("Sheets").join("Other.SchDoc"), "x").unwrap();
        assert_eq!(
            resolve(d.join("Sheets").join("Main.SchDoc").to_str().unwrap()).unwrap(),
            Resolved::Project {
                file: d.join("P.PrjPcb"),
                doc: Some("Main.SchDoc".into())
            }
        );
        assert!(resolve(d.join("Sheets").join("Other.SchDoc").to_str().unwrap()).is_err());
        assert!(resolve(d.join("P.PrjMbd").to_str().unwrap()).is_err());
    }
}
