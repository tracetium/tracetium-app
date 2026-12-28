//! File › Recent Projects (board projects and, Q-262, multi-board assemblies), Q-343 File › Recent Documents and the
//! last used folder of the open dialog.
//! Stored as one path per line in `recent_projects.txt` in the per-user config folder:
//! `TRACETIUM_CONFIG_DIR` if set, else `%APPDATA%\Tracetium` (Windows), `~/Library/Application Support/Tracetium` (macOS),
//! `$XDG_CONFIG_HOME/tracetium` or `~/.config/tracetium` (Linux).
//! Q-343: the documents in `recent_documents.txt` beside it, `<document>\t<project>` per line (see [`load_docs`]).
use std::path::{Path, PathBuf};

/// Most entries kept in the list.
pub const MAX_RECENT: usize = 10;
const FILE: &str = "recent_projects.txt";
const DOC_FILE: &str = "recent_documents.txt";

/// Q-343: one File › Recent Documents entry – the document file and the project it was opened with (`None` for a
/// harness library or a document that is its own project, such as a lone KiCad sheet).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocEntry {
    pub doc: PathBuf,
    pub project: Option<PathBuf>,
}

/// The per-user config folder (not created here).
pub fn config_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("TRACETIUM_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(d));
    }
    if cfg!(target_os = "windows") {
        return std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Tracetium"));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return home.map(|h| h.join("Library/Application Support/Tracetium"));
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(|x| PathBuf::from(x).join("tracetium"))
        .or_else(|| home.map(|h| h.join(".config/tracetium")))
}

/// Read the list (missing file = empty list).
pub fn load(dir: Option<&Path>) -> Vec<PathBuf> {
    let Some(d) = dir else { return Vec::new() };
    std::fs::read_to_string(d.join(FILE))
        .map(|s| {
            s.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(PathBuf::from)
                .take(MAX_RECENT)
                .collect()
        })
        .unwrap_or_default()
}

/// Move `file` to the front of `list` (no duplicates, at most [`MAX_RECENT`]).
pub fn push(list: &mut Vec<PathBuf>, file: &Path) {
    let f = canonical(file);
    list.retain(|p| p != &f);
    list.insert(0, f);
    list.truncate(MAX_RECENT);
}

/// Q-262: whether the entry is a multi-board assembly (`.TrMbd`) rather than a board project.
pub fn is_assembly(p: &Path) -> bool {
    crate::assembly_doc::is_assembly_path(&p.to_string_lossy())
}

/// File › Recent Projects row: the full path, an assembly marked ` (assembly)`.
pub fn menu_label(p: &Path) -> String {
    with_kind(p, p.display().to_string())
}

/// Start page row: the file name, an assembly marked ` (assembly)` (the folder is shown below it).
pub fn start_label(p: &Path) -> String {
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    with_kind(p, name)
}

/// File › Recent Projects row (an assembly with its hover); true when clicked.
pub fn menu_row(ui: &mut egui::Ui, p: &Path) -> bool {
    let mut b = ui.button(menu_label(p));
    if is_assembly(p) {
        b = b.on_hover_text("Multi-board assembly – opens as its own tab");
    }
    b.clicked()
}

/// Start page row: the file name as a link (full path as hover, right-click Open / Copy Path – G27 D5) and the
/// folder below it; true when the user asked to open it.
pub fn start_row(ui: &mut egui::Ui, p: &Path) -> bool {
    let r = ui
        .link(start_label(p))
        .on_hover_text(p.display().to_string());
    let mut open = r.clicked();
    r.context_menu(|ui| {
        if ui.button("Open").clicked() {
            open = true;
            ui.close();
        }
        if ui.button("Copy Path").clicked() {
            ui.ctx().copy_text(p.display().to_string());
            ui.close();
        }
    });
    ui.weak(
        p.parent()
            .map(|d| d.display().to_string())
            .unwrap_or_default(),
    );
    open
}

/// The Messages line for a recent entry that did not open: a vanished assembly says what to do.
pub fn open_error(p: &Path, e: String) -> String {
    if is_assembly(p) && !p.exists() {
        format!(
            "Not found: {} – the assembly was moved or deleted; open it with File › Open Multi-board Assembly…",
            p.display()
        )
    } else {
        e
    }
}

fn with_kind(p: &Path, text: String) -> String {
    if is_assembly(p) {
        format!("{text} (assembly)")
    } else {
        text
    }
}

/// The stored form of a path: canonical where the file exists, without the Windows `\\?\` prefix.
pub fn canonical(p: &Path) -> PathBuf {
    strip_verbatim(&std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()))
}

/// Q-343: read `recent_documents.txt` – `<document>\t<project>` per line; a line without a tab (a hand-made list) is
/// a document without a project. Missing file = empty list.
pub fn load_docs(dir: Option<&Path>) -> Vec<DocEntry> {
    let Some(d) = dir else { return Vec::new() };
    std::fs::read_to_string(d.join(DOC_FILE))
        .map(|s| {
            s.lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| {
                    let (doc, prj) = l.split_once('\t').unwrap_or((l, ""));
                    let prj = prj.trim();
                    DocEntry {
                        doc: PathBuf::from(doc.trim()),
                        project: (!prj.is_empty()).then(|| PathBuf::from(prj)),
                    }
                })
                .take(MAX_RECENT)
                .collect()
        })
        .unwrap_or_default()
}

/// Q-343: move `doc` (opened with `project`) to the front of `list` (no duplicates, at most [`MAX_RECENT`]). A path
/// holding a tab or a line break cannot be stored in the one-line format: nothing is recorded and false returned.
pub fn push_doc(list: &mut Vec<DocEntry>, doc: &Path, project: Option<&Path>) -> bool {
    let bad = |p: &Path| p.to_string_lossy().contains(['\t', '\n', '\r']);
    if bad(doc) || project.is_some_and(bad) {
        return false;
    }
    let doc = canonical(doc);
    let project = project.map(canonical).filter(|p| p != &doc);
    list.retain(|e| e.doc != doc);
    list.insert(0, DocEntry { doc, project });
    list.truncate(MAX_RECENT);
    true
}

/// Q-343: the library file of a library component / footprint key (`Lib.SchLib|RES` -> `Lib.SchLib`); any other
/// document key unchanged – a `|` key is never stored in the list.
pub fn library_of(doc: &str) -> &str {
    doc.split_once('|').map_or(doc, |(lib, _)| lib)
}

/// Q-343: File › Recent Documents row hover – the project the entry opens with.
pub fn doc_hover(e: &DocEntry) -> String {
    match e.project.as_ref().and_then(|p| p.file_name()) {
        Some(n) => format!("Opens with {}", n.to_string_lossy()),
        None => "Opens alone".to_string(),
    }
}

/// Q-343 step 2: the Type column of the All Recent window, from the file extension. Formats of other tools are named
/// by their extension only (FINDINGS Q-343-p2-2, G16); an unknown extension is shown upper-case.
pub fn kind_label(p: &Path) -> String {
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let known = match ext.as_str() {
        "prjpcb" => "Project",
        "trmbd" => "Multi-board assembly",
        "schdoc" => "Schematic",
        "pcbdoc" => "PCB",
        "schlib" => "Schematic library",
        "pcblib" => "PCB library",
        "intlib" => "Integrated library",
        "outjob" => "Output job",
        "trhlib" => "Harness library",
        "trpdn" => "Power analysis setup",
        "kicad_pro" => ".kicad_pro project",
        "kicad_sch" => ".kicad_sch schematic",
        "kicad_pcb" => ".kicad_pcb PCB",
        "" => "File",
        _ => return ext.to_ascii_uppercase(),
    };
    known.to_string()
}

/// Q-343 step 2: the Modified column – local `YYYY-MM-DD HH:MM` of the file, `None` when the file is gone.
pub fn modified_label(p: &Path) -> Option<String> {
    let t = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(
        chrono::DateTime::<chrono::Local>::from(t)
            .format("%Y-%m-%d %H:%M")
            .to_string(),
    )
}

/// Q-343: the Messages line for a recent document that is gone from disk (the entry stays in the list).
pub fn doc_not_found(p: &Path) -> String {
    format!(
        "Not found: {} – the document was moved or deleted",
        p.display()
    )
}

/// Q-343: the Messages line for a recent document its project no longer lists.
pub fn doc_not_listed(doc: &Path, project: &Path) -> String {
    format!(
        "{} is no longer listed in {}",
        doc.display(),
        project.display()
    )
}

/// Windows `canonicalize` returns `\\?\C:\…`; show and store the plain form.
fn strip_verbatim(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => p.to_path_buf(),
    }
}

/// Write the list; errors are returned as a sentence (the caller shows it in Messages).
pub fn save(dir: Option<&Path>, list: &[PathBuf]) -> Result<(), String> {
    let lines = list.iter().map(|p| p.to_string_lossy().to_string());
    write_lines(dir, FILE, lines, "Recent projects")
}

/// Q-343: write `recent_documents.txt`; errors are returned as a sentence (the caller shows it in Messages).
pub fn save_docs(dir: Option<&Path>, list: &[DocEntry]) -> Result<(), String> {
    let lines = list.iter().map(|e| {
        let prj = e.project.as_ref().map(|p| p.to_string_lossy().to_string());
        format!("{}\t{}", e.doc.to_string_lossy(), prj.unwrap_or_default())
    });
    write_lines(dir, DOC_FILE, lines, "Recent documents")
}

pub(crate) fn write_lines(
    dir: Option<&Path>,
    file: &str,
    lines: impl Iterator<Item = String>,
    what: &str,
) -> Result<(), String> {
    let Some(d) = dir else { return Ok(()) };
    let mut s = String::new();
    for l in lines {
        s.push_str(&l);
        s.push('\n');
    }
    std::fs::create_dir_all(d)
        .and_then(|_| std::fs::write(d.join(file), s))
        .map_err(|e| {
            format!(
                "{what} not saved: {}",
                crate::open_input::readable_io_error(&e, d)
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_dedups_and_limits_and_round_trips() {
        let d = std::env::temp_dir().join(format!("tr-recent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let mut l = Vec::new();
        for i in 0..12 {
            push(&mut l, Path::new(&format!("/nowhere/P{i}.PrjPcb")));
        }
        push(&mut l, Path::new("/nowhere/P5.PrjPcb"));
        assert_eq!(l.len(), MAX_RECENT);
        assert_eq!(l[0], PathBuf::from("/nowhere/P5.PrjPcb"));
        assert_eq!(l.iter().filter(|p| p.ends_with("P5.PrjPcb")).count(), 1);
        save(Some(&d), &l).unwrap();
        assert_eq!(load(Some(&d)), l);
        assert!(load(None).is_empty());
    }

    #[test]
    fn assemblies_share_the_list_and_are_marked() {
        let mut l = Vec::new();
        push(&mut l, Path::new("/nowhere/P.PrjPcb"));
        push(&mut l, Path::new("/nowhere/Sys.TrMbd"));
        assert_eq!(
            l,
            vec![
                PathBuf::from("/nowhere/Sys.TrMbd"),
                PathBuf::from("/nowhere/P.PrjPcb")
            ]
        );
        push(&mut l, Path::new("/nowhere/P.PrjPcb"));
        assert_eq!(l[0], PathBuf::from("/nowhere/P.PrjPcb"));
        assert_eq!(l.len(), 2);
        assert!(is_assembly(&l[1]) && !is_assembly(&l[0]));
        assert_eq!(start_label(&l[1]), "Sys.TrMbd (assembly)");
        assert_eq!(start_label(&l[0]), "P.PrjPcb");
        assert_eq!(menu_label(&l[1]), format!("{} (assembly)", l[1].display()));
        assert_eq!(menu_label(&l[0]), l[0].display().to_string());
    }

    #[test]
    fn documents_round_trip_in_their_own_file_and_do_not_mix_with_projects() {
        let d = std::env::temp_dir().join(format!("tr-recent-docs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let prj = PathBuf::from("/nowhere/P.PrjPcb");
        let mut docs = Vec::new();
        for i in 0..12 {
            let doc = format!("/nowhere/S{i}.SchDoc");
            assert!(push_doc(&mut docs, Path::new(&doc), Some(&prj)));
        }
        assert!(push_doc(
            &mut docs,
            Path::new("/nowhere/S5.SchDoc"),
            Some(&prj)
        ));
        assert!(push_doc(&mut docs, Path::new("/nowhere/H.TrHlib"), None));
        assert_eq!(docs.len(), MAX_RECENT);
        assert_eq!(docs[0].doc, PathBuf::from("/nowhere/H.TrHlib"));
        assert_eq!(docs[0].project, None);
        assert_eq!(docs[1].doc, PathBuf::from("/nowhere/S5.SchDoc"));
        assert_eq!(docs[1].project, Some(prj.clone()));
        assert_eq!(
            docs.iter().filter(|e| e.doc.ends_with("S5.SchDoc")).count(),
            1
        );
        let projects = vec![prj.clone()];
        save(Some(&d), &projects).unwrap();
        save_docs(Some(&d), &docs).unwrap();
        assert_eq!(load_docs(Some(&d)), docs);
        // the projects file stays byte for byte what it was before Q-343
        assert_eq!(
            std::fs::read_to_string(d.join(FILE)).unwrap(),
            format!("{}\n", prj.display())
        );
        assert_eq!(load(Some(&d)), projects);
        assert!(load_docs(None).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_line_without_a_tab_is_a_document_without_a_project_and_a_tab_in_a_path_is_not_recorded() {
        let d = std::env::temp_dir().join(format!("tr-recent-docs2-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join(DOC_FILE),
            "/x/A.SchDoc\n\n/x/B.PcbDoc\t/x/P.PrjPcb\n",
        )
        .unwrap();
        let l = load_docs(Some(&d));
        assert_eq!(l.len(), 2);
        assert_eq!(
            (l[0].doc.as_path(), l[0].project.as_deref()),
            (Path::new("/x/A.SchDoc"), None)
        );
        assert_eq!(l[1].project.as_deref(), Some(Path::new("/x/P.PrjPcb")));
        let mut docs = Vec::new();
        assert!(!push_doc(&mut docs, Path::new("/x/a\tb.SchDoc"), None));
        assert!(!push_doc(
            &mut docs,
            Path::new("/x/A.SchDoc"),
            Some(Path::new("/x/p\nq.PrjPcb"))
        ));
        assert!(docs.is_empty());
        // a document that is its own project (a lone KiCad sheet) is stored without a project
        assert!(push_doc(
            &mut docs,
            Path::new("/x/k.kicad_sch"),
            Some(Path::new("/x/k.kicad_sch"))
        ));
        assert_eq!(docs[0].project, None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn library_keys_are_stored_as_their_library_file_and_texts_say_what_happens() {
        assert_eq!(library_of("Lib.SchLib|RES"), "Lib.SchLib");
        assert_eq!(library_of("Fp.PcbLib|R0603"), "Fp.PcbLib");
        assert_eq!(library_of("sub\\Child.SchDoc"), "sub\\Child.SchDoc");
        let e = DocEntry {
            doc: PathBuf::from("/x/A.SchDoc"),
            project: Some(PathBuf::from("/x/P.PrjPcb")),
        };
        assert_eq!(doc_hover(&e), "Opens with P.PrjPcb");
        let alone = DocEntry {
            project: None,
            ..e.clone()
        };
        assert_eq!(doc_hover(&alone), "Opens alone");
        assert_eq!(
            doc_not_found(Path::new("/x/A.SchDoc")),
            "Not found: /x/A.SchDoc – the document was moved or deleted"
        );
        assert_eq!(
            doc_not_listed(Path::new("/x/A.SchDoc"), Path::new("/x/P.PrjPcb")),
            "/x/A.SchDoc is no longer listed in /x/P.PrjPcb"
        );
    }

    #[test]
    fn kind_label_names_our_kinds_and_other_formats_by_extension_only() {
        let k = |f: &str| kind_label(Path::new(f));
        assert_eq!(k("/a/Demo.PrjPcb"), "Project");
        assert_eq!(k("/a/X.TrMbd"), "Multi-board assembly");
        assert_eq!(k("/a/Top.SchDoc"), "Schematic");
        assert_eq!(k("/a/B.PcbDoc"), "PCB");
        assert_eq!(k("/a/L.SchLib"), "Schematic library");
        assert_eq!(k("/a/L.PcbLib"), "PCB library");
        assert_eq!(k("/a/L.IntLib"), "Integrated library");
        assert_eq!(k("/a/J.OutJob"), "Output job");
        assert_eq!(k("/a/H.TrHlib"), "Harness library");
        assert_eq!(k("/a/B.TrPdn"), "Power analysis setup");
        assert_eq!(k("/a/p.kicad_pro"), ".kicad_pro project");
        assert_eq!(k("/a/s.kicad_sch"), ".kicad_sch schematic");
        assert_eq!(k("/a/b.kicad_pcb"), ".kicad_pcb PCB");
        assert_eq!(k("/a/notes.txt"), "TXT");
        assert_eq!(k("/a/README"), "File");
    }

    #[test]
    fn modified_label_is_a_local_minute_and_none_for_a_missing_file() {
        let d = std::env::temp_dir().join(format!("tr-recent-mod-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("x.SchDoc");
        std::fs::write(&f, b"x").unwrap();
        let m = modified_label(&f).unwrap();
        assert_eq!(m.len(), 16, "{m}");
        assert_eq!(&m[4..5], "-");
        assert_eq!(&m[13..14], ":");
        assert_eq!(modified_label(&d.join("gone.SchDoc")), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
