//! One-time take-over of the user data the program kept under its previous product name (Q-132).
//!
//! At the first start the per-user config folder (recent projects, last folder, preferences, dock layout, window
//! geometry, link inbox) is copied from the old folder into [`crate::recent::config_dir`]; when a project is opened, its
//! old recovery folder is copied beside the new one. Copies only – the old folders are never changed or removed, and a
//! file that already exists in the new folder is never overwritten. A marker file in the new config folder makes the
//! config copy happen once. This module is the only place of the program that names the previous product.
use std::path::{Path, PathBuf};

/// The previous product name. // legacy name, migration only
pub const LEGACY_NAME: &str = "Esencium"; // legacy name, migration only

/// Marker file written into the new config folder after the take-over (also written when there was nothing to copy).
pub const MARKER: &str = "migrated_from_previous_name.txt";

/// Environment variable that names the old config folder when `TRACETIUM_CONFIG_DIR` is set (tests, install test).
pub fn legacy_env() -> String {
    format!("{}_CONFIG_DIR", LEGACY_NAME.to_uppercase())
}

/// Recovery folder name the previous product used beside a project.
pub fn legacy_recovery_folder() -> String {
    format!(".{}-recovery", LEGACY_NAME.to_lowercase())
}

/// The per-user config folder of the previous product name (not created, may not exist). With `TRACETIUM_CONFIG_DIR`
/// set (tests, the install test) only an explicitly named old folder ([`legacy_env`]) counts, so a test never reads the
/// user's real data.
pub fn legacy_config_dir() -> Option<PathBuf> {
    if std::env::var_os("TRACETIUM_CONFIG_DIR").is_some_and(|v| !v.is_empty()) {
        return std::env::var_os(legacy_env())
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
    }
    if cfg!(target_os = "windows") {
        return std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(LEGACY_NAME));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return home.map(|h| h.join("Library/Application Support").join(LEGACY_NAME));
    }
    let lower = LEGACY_NAME.to_lowercase();
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(|x| PathBuf::from(x).join(&lower))
        .or_else(|| home.map(|h| h.join(".config").join(&lower)))
}

/// Copy every file of `from` (recursively) into `to` where `to` has no file of that name yet. Returns the number of
/// files copied. `from` is only read.
pub fn copy_missing(from: &Path, to: &Path) -> std::io::Result<usize> {
    let mut n = 0;
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let src = e.path();
        let dst = to.join(e.file_name());
        let ty = e.file_type()?;
        if ty.is_dir() {
            n += copy_missing(&src, &dst)?;
        } else if ty.is_file() && !dst.exists() {
            std::fs::copy(&src, &dst)?;
            n += 1;
        }
    }
    Ok(n)
}

/// Take over the old config folder once: returns the number of files copied (0 when already done, when there is no
/// old folder or when the new folder is unknown). Errors leave the marker unwritten, so the next start tries again.
pub fn config_once(old: Option<&Path>, new: Option<&Path>) -> std::io::Result<usize> {
    let Some(new) = new else { return Ok(0) };
    if new.join(MARKER).exists() {
        return Ok(0);
    }
    let n = match old.filter(|o| o.is_dir() && *o != new) {
        Some(o) => copy_missing(o, new)?,
        None => {
            if !new.is_dir() {
                // nothing to take over and no folder yet: leave the disk alone (the folder appears with the first save)
                return Ok(0);
            }
            0
        }
    };
    std::fs::write(
        new.join(MARKER),
        format!(
            "settings taken over from the previous product name: {n} file(s) from {}\n",
            old.map(|o| o.display().to_string()).unwrap_or_default()
        ),
    )?;
    Ok(n)
}

/// When a project is opened: its old recovery folder is copied to the new recovery folder `new_dir` once (only while
/// the new folder does not exist yet). Returns the number of files copied.
pub fn recovery_once(new_dir: &Path) -> usize {
    if new_dir.exists() {
        return 0;
    }
    let Some(old) = new_dir.parent().map(|p| p.join(legacy_recovery_folder())) else {
        return 0;
    };
    if !old.is_dir() {
        return 0;
    }
    copy_missing(&old, new_dir).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tr_migrate_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn old_config_folder_is_taken_over_once() {
        let root = tmp("cfg");
        let old = root.join(LEGACY_NAME.to_lowercase());
        let new = root.join("tracetium");
        std::fs::create_dir_all(old.join("sub")).unwrap();
        std::fs::write(old.join("recent_projects.txt"), "/p/A.PrjPcb\n").unwrap();
        std::fs::write(old.join("prefs.json"), "{}").unwrap();
        std::fs::write(old.join("sub/x.txt"), "x").unwrap();
        assert_eq!(config_once(Some(&old), Some(&new)).unwrap(), 3);
        assert_eq!(
            std::fs::read_to_string(new.join("recent_projects.txt")).unwrap(),
            "/p/A.PrjPcb\n"
        );
        assert!(new.join("sub/x.txt").is_file() && new.join(MARKER).is_file());
        // the old folder is left as it was
        assert!(old.join("recent_projects.txt").is_file() && old.join("sub/x.txt").is_file());
        // once: a later change of the old folder is not copied again, a new file is not overwritten
        std::fs::write(new.join("recent_projects.txt"), "/p/B.PrjPcb\n").unwrap();
        std::fs::write(old.join("later.txt"), "y").unwrap();
        assert_eq!(config_once(Some(&old), Some(&new)).unwrap(), 0);
        assert!(!new.join("later.txt").exists());
        assert_eq!(
            std::fs::read_to_string(new.join("recent_projects.txt")).unwrap(),
            "/p/B.PrjPcb\n"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn existing_new_files_win_and_missing_old_folder_is_harmless() {
        let root = tmp("keep");
        let old = root.join("old");
        let new = root.join("new");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join("recent_projects.txt"), "old\n").unwrap();
        std::fs::write(new.join("recent_projects.txt"), "new\n").unwrap();
        assert_eq!(config_once(Some(&old), Some(&new)).unwrap(), 0);
        assert_eq!(
            std::fs::read_to_string(new.join("recent_projects.txt")).unwrap(),
            "new\n"
        );
        // no old folder, no new folder: nothing is created
        let none = root.join("none");
        assert_eq!(
            config_once(Some(&root.join("missing")), Some(&none)).unwrap(),
            0
        );
        assert!(!none.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn old_recovery_folder_is_copied_beside_the_project() {
        let root = tmp("rec");
        let old = root.join(legacy_recovery_folder());
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("manifest.json"), "{}").unwrap();
        let new = root.join(crate::autosave::FOLDER);
        assert_eq!(recovery_once(&new), 1);
        assert!(new.join("manifest.json").is_file() && old.join("manifest.json").is_file());
        // the new folder exists now: no second copy
        std::fs::write(old.join("more.txt"), "m").unwrap();
        assert_eq!(recovery_once(&new), 0);
        assert!(!new.join("more.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn legacy_names_follow_the_one_constant() {
        assert_eq!(
            legacy_env(),
            format!("{}_CONFIG_DIR", LEGACY_NAME.to_uppercase())
        );
        assert!(legacy_recovery_folder().ends_with("-recovery"));
    }
}
