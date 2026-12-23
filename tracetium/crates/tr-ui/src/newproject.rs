//! File › New › Project…: the Create Project dialog's model (QUEUE Q-011, P-env-0006 / P-env-0097).
//! Location (folder), project type, project name (validated), "Create project folder" → a new empty PrjPcb.
//! The last used location is kept in `new_project_location.txt` in the per-user config folder.
use std::path::{Path, PathBuf};

const LOCATION_FILE: &str = "new_project_location.txt";

/// Project types listed in the dialog. PCB and (Q-215 ph2) Multi-board can be created in this version; a multi-board
/// project is an assembly of OUR format (`.TrMbd`, spec Q-215 §7b.3) – no `.PrjMbd` is ever written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectType {
    Pcb,
    MultiBoard,
    Harness,
}

impl ProjectType {
    pub const ALL: [ProjectType; 3] = [
        ProjectType::Pcb,
        ProjectType::MultiBoard,
        ProjectType::Harness,
    ];
    pub fn label(self) -> &'static str {
        match self {
            ProjectType::Pcb => "PCB",
            ProjectType::MultiBoard => "Multi-board",
            ProjectType::Harness => "Harness",
        }
    }
    pub fn available(self) -> bool {
        matches!(self, ProjectType::Pcb | ProjectType::MultiBoard)
    }
    pub fn extension(self) -> &'static str {
        match self {
            ProjectType::Pcb => "PrjPcb",
            ProjectType::MultiBoard => tr_model::assembly_file::EXTENSION,
            ProjectType::Harness => "PrjHar",
        }
    }
}

/// State of the open Create Project window.
#[derive(Debug, Clone)]
pub struct NewProject {
    pub location: String,
    pub kind: ProjectType,
    pub name: String,
    pub make_folder: bool,
    pub error: Option<String>,
    /// Browse… without a system folder dialog (QUEUE Q-028): the app's own Choose Folder window.
    pub browse: Option<FolderBrowse>,
    /// Q-294: opened by File › New › Multi-board Assembly… – the kind stays Multi-board (no type row, so the
    /// open board project can never be replaced by mistake) and the window speaks of an assembly.
    pub locked: bool,
    /// Q-353: the template the project is created from (`None` = `<Empty>`); PCB projects only.
    pub template: Option<crate::newproject_template::Template>,
    /// Q-353 (D3 b): the Description – no `.PrjPcb` key for it is known (reviews/Q-353.keys.md), so it is kept on the
    /// open project for this session only and never written to a file. PCB projects only.
    pub description: String,
    /// Q-353 D4: the Template list (`None` = not read yet; read again when the list is opened).
    pub templates: Option<crate::newproject_template::TemplateList>,
}

/// The app's own Choose Folder window (QUEUE Q-028) – shown by Browse… when the system has no folder dialog (Linux
/// without an xdg desktop portal): a path field, the sub-folders of that path (a click goes in), Up, Select Folder.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderBrowse {
    pub path: String,
    /// Why the system folder dialog is not used.
    pub reason: String,
}

impl FolderBrowse {
    pub fn new(start: &Path, reason: &str) -> Self {
        FolderBrowse {
            path: start.to_string_lossy().to_string(),
            reason: reason.to_string(),
        }
    }

    /// The typed path as a folder that exists (quotes and spaces around it ignored), else why not.
    pub fn folder(&self) -> Result<PathBuf, String> {
        let p = crate::open_input::clean_input(&self.path)
            .map(PathBuf::from)
            .ok_or("Type the path of a folder")?;
        if p.is_dir() {
            Ok(p)
        } else if p.exists() {
            Err(format!("{} is a file, not a folder", p.display()))
        } else {
            Err(format!("{} does not exist", p.display()))
        }
    }

    /// Sub-folders of the typed folder, sorted case-insensitively (hidden ones – a leading dot – left out).
    pub fn subfolders(&self) -> Vec<String> {
        let Ok(dir) = self.folder() else {
            return Vec::new();
        };
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.path().is_dir())
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .filter(|n| !n.starts_with('.'))
                    .collect()
            })
            .unwrap_or_default();
        v.sort_by_key(|n| n.to_lowercase());
        v
    }

    /// Go into the sub-folder `name`.
    pub fn enter(&mut self, name: &str) {
        if let Ok(dir) = self.folder() {
            self.path = dir.join(name).to_string_lossy().to_string();
        }
    }

    /// Go to the parent folder (false at the top).
    pub fn up(&mut self) -> bool {
        let Ok(dir) = self.folder() else {
            return false;
        };
        match dir.parent() {
            Some(p) if p != dir && !p.as_os_str().is_empty() => {
                self.path = p.to_string_lossy().to_string();
                true
            }
            _ => false,
        }
    }
}

impl NewProject {
    pub fn new(location: Option<PathBuf>) -> Self {
        NewProject {
            location: location
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default(),
            kind: ProjectType::Pcb,
            name: "PCB_Project".to_string(),
            make_folder: true,
            error: None,
            browse: None,
            locked: false,
            template: None,
            description: String::new(),
            templates: None,
        }
    }

    /// Q-294: File › New › Multi-board Assembly… – the Create Project window locked to a multi-board assembly.
    pub fn assembly(location: Option<PathBuf>) -> Self {
        NewProject {
            kind: ProjectType::MultiBoard,
            name: "Assembly".to_string(),
            locked: true,
            ..NewProject::new(location)
        }
    }

    /// The window title, the name / file / folder words: an assembly when locked, else a project.
    pub fn title(&self) -> &'static str {
        if self.locked {
            "New Multi-board Assembly"
        } else {
            "Create Project"
        }
    }

    /// "Project" or "Assembly" – the noun of the field labels ("<noun> Name", "<noun> file: …").
    pub fn noun(&self) -> &'static str {
        if self.locked {
            "Assembly"
        } else {
            "Project"
        }
    }

    /// The project file the dialog would create (None while location or name is unusable).
    pub fn target(&self) -> Option<PathBuf> {
        let loc = crate::open_input::clean_input(&self.location)?;
        validate_name(&self.name).ok()?;
        let name = self.name.trim();
        let mut dir = PathBuf::from(loc);
        if self.make_folder {
            dir = dir.join(name);
        }
        Some(dir.join(format!("{name}.{}", self.kind.extension())))
    }

    /// Why Create is not possible right now (shown under the fields), None = ready.
    pub fn problem(&self) -> Option<String> {
        if !self.kind.available() {
            return Some(format!(
                "{} projects cannot be created in this version",
                self.kind.label()
            ));
        }
        if crate::open_input::clean_input(&self.location).is_none() {
            return Some(format!(
                "Enter the location (folder) of the new {}",
                self.noun().to_lowercase()
            ));
        }
        if let Err(e) = validate_name(&self.name) {
            return Some(e);
        }
        if self.kind == ProjectType::Pcb {
            if let Some(e) = crate::newproject_template::description_problem(&self.description) {
                return Some(e);
            }
            if let (Some(t), Some(dir)) = (
                &self.template,
                self.target().as_deref().and_then(Path::parent),
            ) {
                if let Some(e) = crate::newproject_template::overlap_problem(t, dir) {
                    return Some(e);
                }
            }
        }
        match self.target() {
            Some(t) if t.exists() => Some(format!("{} already exists", t.display())),
            _ => None,
        }
    }
}

/// Project name rules: starts with a letter or digit; letters, digits, `_`, `-` and inner spaces; leading / trailing
/// spaces are ignored; no reserved device names (AUX, CON, NUL, PRN, COM1-9, LPT1-9); none of `\ . / ? % * : | " < >`.
pub fn validate_name(raw: &str) -> Result<(), String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("Enter a project name".to_string());
    }
    if let Some(c) = name.chars().find(|c| "\\./?%*:|\"<>".contains(*c)) {
        return Err(format!("The project name cannot contain {c}"));
    }
    if !name.chars().next().is_some_and(|c| c.is_alphanumeric()) {
        return Err("The project name must start with a letter or a digit".to_string());
    }
    if let Some(c) = name
        .chars()
        .find(|c| !(c.is_alphanumeric() || *c == '_' || *c == '-' || *c == ' '))
    {
        return Err(format!("The project name cannot contain {c}"));
    }
    let up = name.to_ascii_uppercase();
    let reserved = ["AUX", "CON", "NUL", "PRN"].contains(&up.as_str())
        || ((up.starts_with("COM") || up.starts_with("LPT"))
            && up.len() == 4
            && matches!(up.as_bytes()[3], b'1'..=b'9'));
    if reserved {
        return Err(format!("{name} is a reserved name"));
    }
    Ok(())
}

/// Text of a new empty PCB project (no documents yet). It ends with an empty configuration section: the documents go
/// before it, and the reference tool leaves out a sheet whose section is the last one of the file.
pub fn empty_prjpcb(name: &str) -> String {
    format!(
        "[Design]\r\nVersion=1.0\r\nHierarchyMode=0\r\nOutputPath=Project Outputs for {name}\r\nLogFolderPath=Project Logs for {name}\r\n[Configuration1]\r\nName=\r\n"
    )
}

/// Q-215 ph2: text of a new empty assembly (our `.TrMbd` format, a fresh `asm_` ID, no boards yet).
pub fn empty_assembly(name: &str) -> Result<String, String> {
    tr_model::assembly::Assembly::new(name, &mut tr_model::our_id::OsIds)
        .and_then(|a| a.to_text())
        .map_err(|e| format!("The assembly {name} cannot be written: {e}"))
}

/// Write the new project file (and its folder). Never overwrites an existing file.
pub fn create(np: &NewProject) -> Result<PathBuf, String> {
    create_with_note(np).map(|(f, _)| f)
}

/// [`create`] and, for a project made from a template (Q-353 D2 e), the Messages line saying so. Template and
/// description are ignored for every type but PCB.
pub fn create_with_note(np: &NewProject) -> Result<(PathBuf, Option<String>), String> {
    if let Some(p) = np.problem() {
        return Err(p);
    }
    let file = np.target().ok_or("Enter the location and a valid name")?;
    let dir = file.parent().map(Path::to_path_buf).unwrap_or_default();
    if let (ProjectType::Pcb, Some(t)) = (np.kind, &np.template) {
        let name = np.name.trim();
        let (f, n, links) = crate::newproject_template::create_from_template(t, &dir, name)?;
        let mut note = format!("Created {name} from template {}: {n} files", t.name);
        if links > 0 {
            note.push_str(&format!(", {links} links skipped"));
        }
        return Ok((f, Some(note)));
    }
    std::fs::create_dir_all(&dir).map_err(|e| crate::open_input::readable_io_error(&e, &dir))?;
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&file)
        .map_err(|e| crate::open_input::readable_io_error(&e, &file))?;
    let text = match np.kind {
        ProjectType::MultiBoard => empty_assembly(np.name.trim())?,
        _ => empty_prjpcb(np.name.trim()),
    };
    f.write_all(text.as_bytes())
        .map_err(|e| crate::open_input::readable_io_error(&e, &file))?;
    Ok((file, None))
}

/// The default location: the last one used, else `projects` – the application's projects folder
/// ([`app_projects_dir`], kept in `TracetiumApp::projects_dir`).
pub fn default_location(config: Option<&Path>, projects: Option<&Path>) -> Option<PathBuf> {
    if let Some(s) = config
        .and_then(|d| std::fs::read_to_string(d.join(LOCATION_FILE)).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        return Some(PathBuf::from(s));
    }
    projects.map(Path::to_path_buf)
}

/// D-079 (Q-162): the application's own projects folder `<Documents>/Tracetium/Projects` – the same layout as the
/// reference tool's `<Documents>/<tool>/Projects`. Not created here: the Create Project window and the MCP tool
/// `create_project` create it when a project goes into it.
pub fn app_projects_dir() -> Option<PathBuf> {
    projects_dir_in(&documents_dir()?)
}

/// `<documents>/Tracetium/Projects`.
pub fn projects_dir_in(documents: &Path) -> Option<PathBuf> {
    Some(documents.join("Tracetium").join("Projects"))
}

/// The user's Documents folder: `TRACETIUM_DOCUMENTS_DIR` if set (tests); Windows: the known folder Documents
/// (also when the user moved it), else `%USERPROFILE%\Documents`; Linux: `XDG_DOCUMENTS_DIR`, else the
/// `XDG_DOCUMENTS_DIR=` line of `user-dirs.dirs`, else `~/Documents`; macOS: `~/Documents`.
pub fn documents_dir() -> Option<PathBuf> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    if let Some(d) = env("TRACETIUM_DOCUMENTS_DIR") {
        return Some(PathBuf::from(d));
    }
    #[cfg(windows)]
    if let Some(d) = windows_documents() {
        return Some(d);
    }
    let home = PathBuf::from(env(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?);
    if cfg!(target_os = "linux") {
        if let Some(d) = env("XDG_DOCUMENTS_DIR") {
            return Some(PathBuf::from(d));
        }
        let config = env("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        if let Some(d) = std::fs::read_to_string(config.join("user-dirs.dirs"))
            .ok()
            .and_then(|t| xdg_documents(&t, &home))
        {
            return Some(d);
        }
    }
    Some(home.join("Documents"))
}

/// The Documents folder named by a `user-dirs.dirs` text (`XDG_DOCUMENTS_DIR="$HOME/Dokumenty"`); a value that is
/// only `$HOME` means "no Documents folder" (the XDG rule) and gives `None` like a missing line.
pub fn xdg_documents(text: &str, home: &Path) -> Option<PathBuf> {
    let v = text.lines().find_map(|l| {
        let l = l.trim();
        l.strip_prefix("XDG_DOCUMENTS_DIR=")
            .map(|v| v.trim().trim_matches('"').to_string())
    })?;
    let p = if let Some(rest) = v.strip_prefix("$HOME") {
        let rest = rest.trim_start_matches('/');
        if rest.is_empty() {
            return None;
        }
        home.join(rest)
    } else if v.starts_with('/') {
        PathBuf::from(&v)
    } else {
        return None;
    };
    Some(p)
}

/// The known folder Documents of the signed-in user (`SHGetKnownFolderPath`).
#[cfg(windows)]
#[allow(unsafe_code)] // G6: Win32 SHGetKnownFolderPath + CoTaskMemFree
fn windows_documents() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Documents, SHGetKnownFolderPath};
    let mut p: *mut u16 = std::ptr::null_mut();
    // SAFETY: a documented call with a valid GUID pointer, no flags, the current user's token (null) and an out
    // pointer; the returned string is NUL-terminated and is freed with CoTaskMemFree below, also on failure.
    let hr = unsafe { SHGetKnownFolderPath(&FOLDERID_Documents, 0, std::ptr::null_mut(), &mut p) };
    let mut out = None;
    if hr >= 0 && !p.is_null() {
        let mut n = 0usize;
        // SAFETY: p points at a NUL-terminated UTF-16 string owned by us until CoTaskMemFree
        while unsafe { *p.add(n) } != 0 {
            n += 1;
        }
        // SAFETY: n u16 values were just read from p
        let wide = unsafe { std::slice::from_raw_parts(p, n) };
        let d = PathBuf::from(std::ffi::OsString::from_wide(wide));
        if !d.as_os_str().is_empty() {
            out = Some(d);
        }
    }
    if !p.is_null() {
        // SAFETY: p was allocated by SHGetKnownFolderPath with the COM task allocator
        unsafe { CoTaskMemFree(p as *const core::ffi::c_void) };
    }
    out
}

/// Remember the location for the next new project.
pub fn save_location(config: Option<&Path>, location: &str) -> Result<(), String> {
    let Some(d) = config else { return Ok(()) };
    std::fs::create_dir_all(d)
        .and_then(|_| std::fs::write(d.join(LOCATION_FILE), format!("{}\n", location.trim())))
        .map_err(|e| crate::open_input::readable_io_error(&e, d))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q-294: File › New › Multi-board Assembly… – locked to Multi-board, assembly words, a .TrMbd target in a
    /// folder of its name; the plain Create Project window is unchanged.
    #[test]
    fn assembly_window_is_locked_to_a_trmbd() {
        let np = NewProject::assembly(Some(PathBuf::from("/tmp/x")));
        assert!(np.locked);
        assert_eq!(np.kind, ProjectType::MultiBoard);
        assert_eq!(np.title(), "New Multi-board Assembly");
        assert_eq!(np.noun(), "Assembly");
        let t = np.target().unwrap();
        assert_eq!(
            t,
            PathBuf::from("/tmp/x")
                .join("Assembly")
                .join(format!("Assembly.{}", tr_model::assembly_file::EXTENSION))
        );
        let empty = NewProject::assembly(None);
        assert_eq!(
            empty.problem().as_deref(),
            Some("Enter the location (folder) of the new assembly")
        );
        let plain = NewProject::new(None);
        assert!(!plain.locked);
        assert_eq!(plain.title(), "Create Project");
        assert_eq!(
            plain.problem().as_deref(),
            Some("Enter the location (folder) of the new project")
        );
    }

    /// QUEUE Q-028: the Choose Folder window's model – sub-folders sorted, hidden ones left out, a click goes in, Up
    /// goes back, a file or a missing path is refused with the reason.
    #[test]
    fn folder_browse_lists_enters_and_refuses() {
        let tmp = std::env::temp_dir().join(format!("tr_folderbrowse_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        for d in ["beta", "Alpha", ".hidden", "beta/inner"] {
            std::fs::create_dir_all(tmp.join(d)).unwrap();
        }
        std::fs::write(tmp.join("file.txt"), "x").unwrap();
        let mut b = FolderBrowse::new(&tmp, "no portal");
        assert_eq!(
            b.subfolders(),
            vec!["Alpha".to_string(), "beta".to_string()]
        );
        b.enter("beta");
        assert_eq!(b.folder().unwrap(), tmp.join("beta"));
        assert_eq!(b.subfolders(), vec!["inner".to_string()]);
        assert!(b.up());
        assert_eq!(b.folder().unwrap(), tmp);
        b.path = format!("  \"{}\"  ", tmp.join("file.txt").display());
        assert!(b.folder().unwrap_err().contains("is a file"));
        assert!(b.subfolders().is_empty());
        b.path = tmp.join("missing").to_string_lossy().to_string();
        assert!(b.folder().unwrap_err().contains("does not exist"));
        assert!(!b.up(), "no folder, no parent");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn name_rules() {
        assert!(validate_name("PCB_Project").is_ok());
        assert!(validate_name("  Motor drive-2 ").is_ok());
        assert!(validate_name("").is_err());
        assert!(validate_name("_x").is_err());
        assert!(validate_name("a.b").is_err());
        assert!(validate_name("a/b").is_err());
        assert!(validate_name("a#b").is_err());
        assert!(validate_name("con").is_err());
        assert!(validate_name("COM3").is_err());
        assert!(validate_name("LPT9").is_err());
        assert!(validate_name("COM10").is_ok());
        assert!(validate_name("COM0").is_ok());
    }

    #[test]
    fn create_writes_an_openable_empty_project_and_never_overwrites() {
        let tmp = std::env::temp_dir().join(format!("tr_newproj_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let mut np = NewProject::new(Some(tmp.clone()));
        np.name = "Alpha".into();
        let f = create(&np).unwrap();
        assert_eq!(f, tmp.join("Alpha").join("Alpha.PrjPcb"));
        let p = tr_io_refeda::project::read_prjpcb(&f).unwrap();
        assert_eq!(p.name, "Alpha");
        assert!(p.documents.is_empty());
        // the documents go before the section the file ends with
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(
            text.ends_with("\r\n[Configuration1]\r\nName=\r\n"),
            "{text}"
        );
        assert!(np.problem().unwrap().ends_with("already exists"));
        assert!(create(&np).is_err());
        np.make_folder = false;
        np.name = "Beta".into();
        assert_eq!(create(&np).unwrap(), tmp.join("Beta.PrjPcb"));
        // Q-215 ph2: Multi-board writes an empty assembly of our format (never a .PrjMbd)
        np.kind = ProjectType::MultiBoard;
        np.name = "Sys".into();
        let a = create(&np).unwrap();
        assert_eq!(a, tmp.join("Sys.TrMbd"));
        let asm = tr_model::assembly::Assembly::from_bytes(&std::fs::read(&a).unwrap()).unwrap();
        assert_eq!(asm.name, "Sys");
        assert_eq!(asm.boards().count(), 0);
        assert!(!tmp.join("Sys.PrjMbd").exists());
        np.kind = ProjectType::Harness;
        np.name = "Gamma".into();
        assert!(create(&np).is_err());
        assert!(!tmp.join("Gamma.PrjHar").exists());
        // Q-162 (D-079): nothing remembered → the application's projects folder; else the last location
        let projects = tmp.join("Documents").join("Tracetium").join("Projects");
        assert_eq!(
            default_location(Some(&tmp), Some(&projects)),
            Some(projects.clone())
        );
        assert_eq!(default_location(None, None), None);
        save_location(Some(&tmp), "/x/y").unwrap();
        assert_eq!(
            default_location(Some(&tmp), Some(&projects)),
            Some(PathBuf::from("/x/y"))
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Q-162 (D-079): `<Documents>/Tracetium/Projects`; the Linux Documents folder from `user-dirs.dirs`.
    #[test]
    fn the_projects_folder_is_tracetium_projects_in_the_documents_folder() {
        assert_eq!(
            projects_dir_in(Path::new("/home/u/Documents")),
            Some(PathBuf::from("/home/u/Documents/Tracetium/Projects"))
        );
        let home = Path::new("/home/u");
        let dirs = "# written by xdg-user-dirs-update\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOCUMENTS_DIR=\"$HOME/Dokumenty\"\n";
        assert_eq!(
            xdg_documents(dirs, home),
            Some(PathBuf::from("/home/u/Dokumenty"))
        );
        assert_eq!(
            xdg_documents("XDG_DOCUMENTS_DIR=\"/data/docs\"", home),
            Some(PathBuf::from("/data/docs"))
        );
        // "$HOME" alone = no Documents folder; no line; a relative value
        assert_eq!(xdg_documents("XDG_DOCUMENTS_DIR=\"$HOME/\"", home), None);
        assert_eq!(xdg_documents("XDG_MUSIC_DIR=\"$HOME/Music\"", home), None);
        assert_eq!(xdg_documents("XDG_DOCUMENTS_DIR=\"docs\"", home), None);
    }
}
