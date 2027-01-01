//! The temporary file a document is written to before it replaces the old one. It is always a file this program has
//! just created: whatever already has the name stays as it is (Q-442 review).

use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// Names tried before a write gives up.
const NAMES: u32 = 100;

/// A new file beside a document. Dropped without [`Temp::replace`] – an error, a failed self-check – it is deleted.
#[derive(Debug)]
pub struct Temp {
    path: PathBuf,
    done: bool,
}

impl Temp {
    /// An empty file beside `target`, for example `Board.PcbDoc.tmp` for `kind` = `PcbDoc`, or `Board.PcbDoc.<n>.tmp`
    /// when that name is taken. A folder of the name is an error. Every error names the path.
    pub fn beside(target: &Path, kind: &str) -> Result<Temp> {
        let mut taken = None;
        for n in 1..=NAMES {
            let path = target.with_extension(match n {
                1 => format!("{kind}.tmp"),
                n => format!("{kind}.{n}.tmp"),
            });
            if path.is_dir() {
                return Err(at(&path, Error::other("a folder has this name")));
            }
            match std::fs::File::create_new(&path) {
                Ok(_) => return Ok(Temp { path, done: false }),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => taken = Some(at(&path, e)),
                Err(e) => return Err(at(&path, e)),
            }
        }
        Err(taken.unwrap_or_else(|| Error::other("no name for a temporary file")))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The file takes the place of `target` in one step.
    pub fn replace(mut self, target: &Path) -> Result<()> {
        std::fs::rename(&self.path, target).map_err(|e| at(target, e))?;
        self.done = true;
        Ok(())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        if !self.done {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn at(path: &Path, e: Error) -> Error {
    Error::new(e.kind(), format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_are_taken_are_left_alone_and_only_our_file_goes() {
        let dir = std::env::temp_dir().join(format!("tr_temp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let doc = dir.join("a.b.SchDoc");
        let first = dir.join("a.b.SchDoc.tmp");
        std::fs::write(&first, "not ours").unwrap();
        // given up: ours is deleted
        let t = Temp::beside(&doc, "SchDoc").unwrap();
        assert_eq!(t.path(), dir.join("a.b.SchDoc.2.tmp"));
        let second = Temp::beside(&doc, "SchDoc").unwrap();
        assert_eq!(second.path(), dir.join("a.b.SchDoc.3.tmp"));
        drop((t, second));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        // finished: it is the document
        let t = Temp::beside(&doc, "SchDoc").unwrap();
        std::fs::write(t.path(), "new").unwrap();
        t.replace(&doc).unwrap();
        assert_eq!(std::fs::read_to_string(&doc).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "not ours");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        // a target that cannot be replaced: named, ours is deleted
        let folder = dir.join("F.SchDoc");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("x"), "x").unwrap();
        let t = Temp::beside(&folder, "SchDoc").unwrap();
        let e = t.replace(&folder).unwrap_err();
        assert!(e.to_string().contains("F.SchDoc"), "{e}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
        // a folder of the name, and no free name
        std::fs::create_dir(dir.join("D.SchDoc.tmp")).unwrap();
        let e = Temp::beside(&dir.join("D.SchDoc"), "SchDoc").unwrap_err();
        assert!(e.to_string().contains("D.SchDoc.tmp"), "{e}");
        for n in 2..=NAMES {
            std::fs::write(dir.join(format!("a.b.SchDoc.{n}.tmp")), "x").unwrap();
        }
        let e = Temp::beside(&doc, "SchDoc").unwrap_err();
        assert!(e.to_string().contains("a.b.SchDoc.100.tmp"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
