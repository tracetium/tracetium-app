//! The snippets folder on disk: which files and folders it has, their pictures, and the names a new one may have.
//! Files are listed and read on a thread of their own, so a slow drive or a large file never holds the window, and a file
//! that cannot be read is a row with its reason.
use super::file::{self, Kind, Snippet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use tr_model::sch::{SchKind, Sheet};
use tr_render::board::BoardScene;

/// Kept in the config folder: the path of the snippets folder.
const FOLDER_FILE: &str = "snippets_folder.txt";
/// How deep and how much the folder is searched: somebody may choose the root of a drive.
const MAX_DEPTH: usize = 8;
const MAX_ENTRIES: usize = 20_000;

/// `<Documents>/Tracetium/Snippets`, beside the projects folder. Not created here.
pub fn default_folder() -> Option<PathBuf> {
    Some(
        crate::newproject::documents_dir()?
            .join("Tracetium")
            .join("Snippets"),
    )
}

/// The folder chosen last.
pub fn load_folder(config: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(config.join(FOLDER_FILE)).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

/// Remember the folder for the next start.
pub fn save_folder(config: &Path, folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(config)
        .and_then(|_| std::fs::write(config.join(FOLDER_FILE), format!("{}\n", folder.display())))
        .map_err(|e| crate::open_input::readable_io_error(&e, config))
}

/// Why `name` cannot be the name of a file or folder here, on any of the systems.
pub fn name_problem(name: &str) -> Option<String> {
    let n = name.trim();
    if n.is_empty() {
        return Some("Enter a name".into());
    }
    if n.chars().count() > 100 {
        return Some("The name is longer than 100 characters".into());
    }
    if let Some(c) = n
        .chars()
        .find(|c| c.is_control() || "\\/:*?\"<>|".contains(*c))
    {
        return Some(match c {
            c if c.is_control() => "The name cannot contain a control character".into(),
            c => format!("The name cannot contain {c}"),
        });
    }
    if n.starts_with('.') || n.ends_with('.') {
        return Some("The name cannot start or end with a dot".into());
    }
    let stem = n.split('.').next().unwrap_or(n).trim().to_ascii_uppercase();
    let port = |p: &str| {
        stem.strip_prefix(p)
            .is_some_and(|d| d.len() == 1 && d.as_bytes()[0].is_ascii_digit())
    };
    if ["AUX", "CON", "NUL", "PRN"].contains(&stem.as_str()) || port("COM") || port("LPT") {
        return Some(format!("{n} is a reserved name"));
    }
    None
}

/// The folder typed in a window (`Power/Buck`, empty = the snippets folder itself) below the snippets folder.
pub fn subfolder(typed: &str) -> Result<PathBuf, String> {
    let mut p = PathBuf::new();
    for part in typed.split(['/', '\\']).filter(|s| !s.trim().is_empty()) {
        match name_problem(part) {
            Some(e) => return Err(e.replacen("The name", "The folder name", 1)),
            None => p.push(part.trim()),
        }
    }
    Ok(p)
}

/// What tells one state of a file from another: time of the last change and size.
pub type Stamp = (Option<std::time::SystemTime>, u64);

/// One snippet file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    /// The folder below the snippets folder with `/` between the parts, empty for the snippets folder itself.
    pub folder: String,
    pub name: String,
    pub kind: Kind,
    pub stamp: Stamp,
}

/// What the snippets folder holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// Folders below the snippets folder, also empty ones.
    pub folders: Vec<String>,
    /// Folders that could not be read, and whether the list ends early.
    pub notes: Vec<String>,
}

fn slashed(rel: &Path) -> String {
    let parts: Vec<_> = rel.iter().map(|p| p.to_string_lossy()).collect();
    parts.join("/")
}

/// List `root`; a folder that does not exist yet has nothing in it.
pub fn list(root: &Path) -> Listing {
    let mut l = Listing::default();
    let mut open = vec![(root.to_path_buf(), 0)];
    let mut seen = 0;
    while let Some((dir, depth)) = open.pop() {
        let rows = match std::fs::read_dir(&dir) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                l.notes.push(crate::open_input::readable_io_error(&e, &dir));
                continue;
            }
        };
        let folder = slashed(dir.strip_prefix(root).unwrap_or(Path::new("")));
        for row in rows.flatten() {
            seen += 1;
            if seen > MAX_ENTRIES {
                l.notes.push(format!(
                    "Only the first {MAX_ENTRIES} files are searched: choose a smaller folder"
                ));
                open.clear();
                break;
            }
            let path = row.path();
            let name = row.file_name().to_string_lossy().to_string();
            // a link to a folder is not followed: it may lead back
            let Ok(t) = row.file_type() else { continue };
            if t.is_dir() {
                if !name.starts_with('.') && depth < MAX_DEPTH {
                    l.folders
                        .push(slashed(path.strip_prefix(root).unwrap_or(&path)));
                    open.push((path, depth + 1));
                }
                continue;
            }
            let (Some(kind), Ok(meta)) = (Kind::of(&path), std::fs::metadata(&path)) else {
                continue;
            };
            if name.starts_with('.') || !meta.is_file() {
                continue;
            }
            l.entries.push(Entry {
                name: path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into(),
                folder: folder.clone(),
                kind,
                stamp: (meta.modified().ok(), meta.len()),
                path,
            });
        }
    }
    let key = |e: &Entry| {
        (
            e.folder.to_lowercase(),
            e.name.to_lowercase(),
            e.path.clone(),
        )
    };
    l.entries.sort_by_cached_key(key);
    l.folders.sort_by_cached_key(|f| f.to_lowercase());
    l
}

/// What the panel draws for a file.
pub enum Picture {
    Sheet(Box<Sheet>, tr_model::Rect),
    Board(Box<BoardScene>, tr_model::Rect),
}

/// A read file: its picture and one line about what is in it.
pub struct Shown {
    pub picture: Picture,
    pub about: String,
}

fn counted(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// Read a file for the panel.
fn show(path: &Path) -> Result<Shown, String> {
    Ok(match file::read(path)? {
        Snippet::Sheet(s, _) => {
            let parts = s.of_kind(SchKind::Component).count();
            let area = file::picture_box(&s);
            let (area, about) = match area.is_empty() {
                true => (
                    tr_model::Rect::new(
                        tr_model::Point::ORIGIN,
                        tr_model::Point::new(s.width, s.height),
                    ),
                    "empty sheet".to_string(),
                ),
                false => (area, format!("sheet, {}", counted(parts, "part"))),
            };
            Shown {
                about,
                picture: Picture::Sheet(s, area),
            }
        }
        Snippet::Board(b, _, notes) => Shown {
            about: format!(
                "board, {}, {}{}",
                counted(b.components().len(), "part"),
                counted(usize::from(b.copper_count()), "copper layer"),
                // a file read in part says so in its row (review PR 229 r1-3)
                match notes.is_empty() {
                    true => String::new(),
                    false => format!(", read in part: {}", notes.join("; ")),
                }
            ),
            picture: Picture::Board(Box::new(tr_render::board::build_scene(&b)), b.bbox()),
        },
    })
}

/// [`show`], where a reader that gives up on a damaged file costs that file only.
fn show_safely(path: &Path) -> Result<Shown, String> {
    std::panic::catch_unwind(|| show(path))
        .unwrap_or_else(|_| Err("the file is damaged and cannot be read".into()))
}

enum Job {
    List(PathBuf),
    Show(PathBuf, Stamp),
}

/// What the thread found.
pub enum Found {
    List(PathBuf, Listing),
    Show(PathBuf, Stamp, Result<Arc<Shown>, String>),
}

/// The thread that lists and reads; it ends when this is dropped.
pub struct Reader {
    jobs: Sender<Job>,
    found: Receiver<Found>,
}

impl Reader {
    pub fn start(ctx: &egui::Context) -> Result<Reader, String> {
        let (jobs, todo) = channel::<Job>();
        let (tell, found) = channel();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("snippets".into())
            .spawn(move || {
                for job in todo {
                    let f = match job {
                        Job::List(root) => {
                            let l = list(&root);
                            Found::List(root, l)
                        }
                        Job::Show(path, stamp) => {
                            let s = show_safely(&path).map(Arc::new);
                            Found::Show(path, stamp, s)
                        }
                    };
                    if tell.send(f).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Reader { jobs, found })
    }

    pub fn list(&self, root: &Path) {
        // a thread that ended leaves the panel as it is
        let _ = self.jobs.send(Job::List(root.to_path_buf()));
    }

    pub fn show(&self, e: &Entry) {
        let _ = self.jobs.send(Job::Show(e.path.clone(), e.stamp));
    }

    pub fn found(&self) -> Vec<Found> {
        self.found.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_work_on_every_system() {
        for ok in ["Buck 3V3", "USB-C", "R+C", "Zdroj č. 2", "COM10", "Console"] {
            assert_eq!(name_problem(ok), None, "{ok}");
        }
        for bad in [
            "", "  ", "a/b", "a:b", "x.", ".x", "con", "NUL.txt", "lpt1", "a\nb",
        ] {
            assert!(name_problem(bad).is_some(), "{bad:?}");
        }
        assert!(name_problem(&"x".repeat(101)).is_some());
    }

    #[test]
    fn a_typed_folder_stays_below_the_snippets_folder() {
        assert_eq!(subfolder(""), Ok(PathBuf::new()));
        assert_eq!(
            subfolder("/Power \\ Buck/"),
            Ok(Path::new("Power").join("Buck"))
        );
        for bad in ["..", "../x", "a/../../x", "C:\\x", "a/."] {
            assert!(subfolder(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_folder_is_listed_with_its_folders() {
        let d = std::env::temp_dir().join(format!("tr-snip-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(list(&d), Listing::default());
        std::fs::create_dir_all(d.join("Power/Buck")).unwrap();
        std::fs::create_dir_all(d.join(".git")).unwrap();
        for f in [
            "b.PcbDoc",
            "A.schdoc",
            "note.txt",
            ".x.SchDoc",
            "Power/Buck/c.SchDoc",
        ] {
            std::fs::write(d.join(f), "x").unwrap();
        }
        let l = list(&d);
        let rows: Vec<_> = (l.entries.iter())
            .map(|e| (e.folder.as_str(), e.name.as_str(), e.kind))
            .collect();
        assert_eq!(
            rows,
            [
                ("", "A", Kind::Sheet),
                ("", "b", Kind::Board),
                ("Power/Buck", "c", Kind::Sheet)
            ]
        );
        assert_eq!(l.folders, ["Power", "Power/Buck"]);
        assert!(l.notes.is_empty());
    }
}
