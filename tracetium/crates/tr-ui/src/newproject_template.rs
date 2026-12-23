//! Q-353 (P-env-0096): project templates for File › New › Project… – a template is a sub-folder of
//! `<Documents>/Tracetium/Templates` holding exactly ONE `.PrjPcb` at its top level (the user's own folders; the app
//! never creates or fills them). Creating from a template copies the folder into the new project folder: a
//! pre-flight walk first (links not followed, generated folders skipped, bounded size, no overlap with the template,
//! no existing destination), then every file with `create_new`, so nothing is ever overwritten. Plan:
//! reviews/Q-353.plan.md D1 / D2, conditions Q-353-p2-1 / p2-2 (reviews/Q-353.keys.md).
use std::path::{Component, Path, PathBuf};

/// D2 a: at most this many files in a template …
pub const MAX_FILES: usize = 5_000;
/// … and at most this many folder levels below it.
pub const MAX_DEPTH: usize = 16;

/// One usable template folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    /// The folder name (shown in the Template list).
    pub name: String,
    pub folder: PathBuf,
    /// The one `.PrjPcb` at the top of the folder.
    pub prjpcb: PathBuf,
    /// Its file stem (the old project name inside it, may differ from the folder name).
    pub stem: String,
}

/// `<documents>/Tracetium/Templates`.
pub fn templates_dir_in(documents: &Path) -> PathBuf {
    documents.join("Tracetium").join("Templates")
}

/// The application's templates folder (`None` when there is no Documents folder).
pub fn app_templates_dir() -> Option<PathBuf> {
    Some(templates_dir_in(&crate::newproject::documents_dir()?))
}

fn is_prjpcb(p: &Path) -> bool {
    p.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("PrjPcb"))
}

/// The templates in `dir`, sorted case-insensitively, and the number of folders skipped because they hold no or
/// several `.PrjPcb` files. Hidden folders (leading dot) and links are left out without counting.
pub fn list_templates(dir: &Path) -> (Vec<Template>, usize) {
    let mut out = Vec::new();
    let mut skipped = 0;
    let Ok(rd) = std::fs::read_dir(dir) else {
        return (out, 0);
    };
    for e in rd.flatten() {
        if !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let folder = e.path();
        let prj: Vec<PathBuf> = std::fs::read_dir(&folder)
            .map(|r| {
                r.flatten()
                    .filter(|f| f.file_type().is_ok_and(|t| t.is_file()))
                    .map(|f| f.path())
                    .filter(|p| is_prjpcb(p))
                    .collect()
            })
            .unwrap_or_default();
        match prj.as_slice() {
            [p] => out.push(Template {
                name,
                folder: folder.clone(),
                stem: p
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default(),
                prjpcb: p.clone(),
            }),
            _ => skipped += 1,
        }
    }
    out.sort_by_key(|t| t.name.to_lowercase());
    (out, skipped)
}

/// What a copy of a template writes (paths relative to the template folder), found before anything is written.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CopyPlan {
    pub dirs: Vec<PathBuf>,
    pub files: Vec<PathBuf>,
    /// Symbolic links / junctions met on the walk: never followed, never copied.
    pub links_skipped: usize,
}

/// Generated folders a template copy leaves out (history, previews, outputs and logs of the template project).
fn generated_folder(name: &str) -> bool {
    let l = name.to_lowercase();
    l == "history"
        || l == "__previews"
        || l.starts_with("project outputs for ")
        || l.starts_with("project logs for ")
}

/// D2 a: the pre-flight walk of a template folder with `symlink_metadata` (links skipped and counted), bounded by
/// `max_files` and `max_depth`.
pub fn plan_copy(t: &Template, max_files: usize, max_depth: usize) -> Result<CopyPlan, String> {
    fn walk(
        root: &Path,
        rel: &Path,
        depth: usize,
        lim: (usize, usize),
        plan: &mut CopyPlan,
    ) -> Result<(), String> {
        let dir = root.join(rel);
        let mut entries: Vec<_> = std::fs::read_dir(&dir)
            .map_err(|e| crate::open_input::readable_io_error(&e, &dir))?
            .flatten()
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let path = e.path();
            let md = std::fs::symlink_metadata(&path)
                .map_err(|err| crate::open_input::readable_io_error(&err, &path))?;
            let r = rel.join(e.file_name());
            let ft = md.file_type();
            if ft.is_symlink() {
                plan.links_skipped += 1;
            } else if ft.is_dir() {
                if generated_folder(&e.file_name().to_string_lossy()) {
                    continue;
                }
                if depth + 1 > lim.1 {
                    return Err(format!(
                        "The template is too deep ({} has more than {} folder levels)",
                        root.display(),
                        lim.1
                    ));
                }
                plan.dirs.push(r.clone());
                walk(root, &r, depth + 1, lim, plan)?;
            } else if ft.is_file() {
                plan.files.push(r);
                if plan.files.len() > lim.0 {
                    return Err(format!(
                        "The template is too large ({} holds more than {} files)",
                        root.display(),
                        lim.0
                    ));
                }
            }
        }
        Ok(())
    }
    let mut plan = CopyPlan::default();
    walk(
        &t.folder,
        Path::new(""),
        0,
        (max_files, max_depth),
        &mut plan,
    )?;
    Ok(plan)
}

/// Q-353-p2-1: `p` as the system would resolve it once created – the nearest EXISTING ancestor canonicalized, the
/// remaining components appended (nothing is created). `None` when the path holds `..` anywhere (Windows would
/// resolve it lexically, Linux through links – refused on both) or no ancestor exists.
pub fn resolve_fresh(p: &Path) -> Option<PathBuf> {
    if p.components().any(|c| c == Component::ParentDir) {
        return None;
    }
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = p.to_path_buf();
    loop {
        if let Ok(c) = std::fs::canonicalize(&cur) {
            let mut out = c;
            for n in rest.iter().rev() {
                out.push(n);
            }
            return Some(out);
        }
        match cur.components().next_back() {
            Some(Component::Normal(n)) => rest.push(n.to_os_string()),
            Some(Component::CurDir) => {}
            _ => return None,
        }
        if !cur.pop() {
            return None;
        }
    }
}

/// D2 b: why the new project folder `dir` cannot take a copy of the template (inside the template folder or equal
/// to it), None = fine.
pub fn overlap_problem(t: &Template, dir: &Path) -> Option<String> {
    let Some(target) = resolve_fresh(dir) else {
        return Some(format!(
            "{} cannot be used as the new project folder (it holds ..)",
            dir.display()
        ));
    };
    let Ok(tmpl) = std::fs::canonicalize(&t.folder) else {
        return Some(format!("The template {} no longer exists", t.name));
    };
    target.starts_with(&tmpl).then(|| {
        format!(
            "The new project folder lies inside the template {} – choose another location",
            t.name
        )
    })
}

/// Where the relative template path `rel` goes: the template `.PrjPcb` becomes `<name>.PrjPcb`, the rest keeps its
/// name (renaming documents on template use is UNVERIFIED in the reference tool – kept).
fn destination(t: &Template, rel: &Path, name: &str) -> PathBuf {
    if t.prjpcb.file_name().is_some_and(|f| rel == Path::new(f)) {
        PathBuf::from(format!("{name}.PrjPcb"))
    } else {
        rel.to_path_buf()
    }
}

/// D2: copy template `t` into `dir` as project `name`; returns the new `.PrjPcb`, the number of files written and of
/// links skipped. Every check runs before the first write; a write error names the files already written (they are
/// never removed by the app).
pub fn create_from_template(
    t: &Template,
    dir: &Path,
    name: &str,
) -> Result<(PathBuf, usize, usize), String> {
    create_with_limits(t, dir, name, MAX_FILES, MAX_DEPTH)
}

fn create_with_limits(
    t: &Template,
    dir: &Path,
    name: &str,
    max_files: usize,
    max_depth: usize,
) -> Result<(PathBuf, usize, usize), String> {
    if let Some(p) = overlap_problem(t, dir) {
        return Err(p);
    }
    let plan = plan_copy(t, max_files, max_depth)?;
    let dests: Vec<PathBuf> = plan
        .files
        .iter()
        .map(|r| dir.join(destination(t, r, name)))
        .collect();
    let mut seen = std::collections::HashSet::new();
    for d in &dests {
        if std::fs::symlink_metadata(d).is_ok() {
            return Err(format!("{} already exists", d.display()));
        }
        let key = d.to_string_lossy().to_string();
        let key = if cfg!(windows) {
            key.to_lowercase()
        } else {
            key
        };
        if !seen.insert(key) {
            return Err(format!(
                "Two template files would both be written as {}",
                d.display()
            ));
        }
    }
    let bytes = std::fs::read(&t.prjpcb)
        .map_err(|e| crate::open_input::readable_io_error(&e, &t.prjpcb))?;
    let prj_bytes = tr_io_refeda::project::retarget_prjpcb(&bytes, &t.stem, name)?;
    let prj_bytes = tr_io_refeda::project::end_after_documents_bytes(prj_bytes);
    let new_prj = dir.join(format!("{name}.PrjPcb"));
    std::fs::create_dir_all(dir).map_err(|e| crate::open_input::readable_io_error(&e, dir))?;
    for d in &plan.dirs {
        let p = dir.join(d);
        std::fs::create_dir_all(&p).map_err(|e| crate::open_input::readable_io_error(&e, &p))?;
    }
    let mut written: Vec<String> = Vec::new();
    for (rel, dest) in plan.files.iter().zip(&dests) {
        let r = write_new(
            &t.folder.join(rel),
            dest,
            (dest == &new_prj).then_some(&prj_bytes),
        );
        if let Err(e) = r {
            return Err(if written.is_empty() {
                e
            } else {
                format!(
                    "{e} – already written (not removed): {}",
                    written.join(", ")
                )
            });
        }
        written.push(dest.display().to_string());
    }
    Ok((new_prj, written.len(), plan.links_skipped))
}

/// D2 c: one file written with `create_new` (a file created in between is never overwritten): `bytes`, else a copy
/// of `src`.
fn write_new(src: &Path, dest: &Path, bytes: Option<&Vec<u8>>) -> Result<(), String> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)
        .map_err(|e| crate::open_input::readable_io_error(&e, dest))?;
    match bytes {
        Some(b) => f
            .write_all(b)
            .map_err(|e| crate::open_input::readable_io_error(&e, dest)),
        None => {
            let mut s = std::fs::File::open(src)
                .map_err(|e| crate::open_input::readable_io_error(&e, src))?;
            std::io::copy(&mut s, &mut f)
                .map(|_| ())
                .map_err(|e| crate::open_input::readable_io_error(&e, dest))
        }
    }
}

/// The Template list of the Create Project window (Q-353 D4), read once when the window opens and again when the
/// list is opened or the folder created: each template with its hover (folder + file count, or why it cannot be
/// copied), the number of skipped folders and whether the templates folder exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateList {
    pub items: Vec<(Template, String)>,
    pub skipped: usize,
    pub exists: bool,
}

/// [`TemplateList`] of `dir`.
pub fn template_list(dir: &Path) -> TemplateList {
    let (ts, skipped) = list_templates(dir);
    let items = ts
        .into_iter()
        .map(|t| {
            let n = match plan_copy(&t, MAX_FILES, MAX_DEPTH) {
                Ok(p) => format!("{} files", p.files.len()),
                Err(e) => e,
            };
            let hover = format!("{}\n{n}", t.folder.display());
            (t, hover)
        })
        .collect();
    TemplateList {
        items,
        skipped,
        exists: dir.is_dir(),
    }
}

/// D3 d: why the Description text cannot be used (None = fine): one line, no control characters, at most 255
/// characters.
pub fn description_problem(s: &str) -> Option<String> {
    if s.chars().any(char::is_control) {
        return Some(
            "The description must be one line – line breaks, tabs and other control characters are not allowed"
                .to_string(),
        );
    }
    let n = s.chars().count();
    (n > 255).then(|| format!("The description is {n} characters long – at most 255"))
}

#[cfg(test)]
#[path = "newproject_template_tests.rs"]
mod tests;
