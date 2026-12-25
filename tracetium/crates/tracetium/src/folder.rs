//! Toast › Open folder (audit F-E08): show an output folder in the system file manager without starting a program
//! from this process.
//! - Windows: the shell's own "open" verb on the folder (ShellExecuteW) – Explorer shows it.
//! - Linux / BSD: the xdg desktop portal `org.freedesktop.portal.OpenURI.OpenDirectory(parent_window s, fd h,
//!   options a{sv}) -> handle o` over the D-Bus session bus (zbus, already in the tree – same rules as portal.rs:
//!   a session address that would start a program is refused). Portals without OpenDirectory (interface version < 3)
//!   get `OpenFile` with the same folder descriptor (the portal opens it with the folder handler).
//! - macOS: not available yet → `Err(reason)`; the app then names the folder in Messages.
//!
//! Protocol source: xdg-desktop-portal documentation (org.freedesktop.portal.OpenURI).

use std::path::Path;

#[cfg(all(unix, not(target_os = "macos")))]
mod imp {
    use std::collections::HashMap;
    use std::os::fd::AsFd;
    use std::path::Path;

    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{Fd, OwnedObjectPath, Value};

    pub const DEST: &str = "org.freedesktop.portal.Desktop";
    pub const PATH: &str = "/org/freedesktop/portal/desktop";
    pub const IFACE: &str = "org.freedesktop.portal.OpenURI";

    pub fn open_folder(dir: &Path) -> Result<(), String> {
        if crate::portal::session_address_spawns(
            std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().as_deref(),
        ) {
            return Err("the D-Bus session address would start a program".into());
        }
        let conn = Connection::session().map_err(|e| format!("no D-Bus session bus ({e})"))?;
        open_folder_on(&conn, dir)
    }

    /// [`open_folder`] on a given bus connection (tests and the installed ui-script use a private bus with a
    /// stand-in portal).
    pub fn open_folder_on(conn: &Connection, dir: &Path) -> Result<(), String> {
        if !dir.is_dir() {
            return Err(format!("{} is not a folder", dir.display()));
        }
        let folder = std::fs::File::open(dir).map_err(|e| format!("cannot open it ({e})"))?;
        let proxy = Proxy::new(conn, DEST, PATH, IFACE)
            .map_err(|e| format!("no xdg desktop portal ({e})"))?;
        let token = format!("tracetium_dir_{}", std::process::id());
        let options = || {
            let mut o: HashMap<&str, Value<'_>> = HashMap::new();
            o.insert("handle_token", Value::from(token.clone()));
            o
        };
        let first: zbus::Result<OwnedObjectPath> =
            proxy.call("OpenDirectory", &("", Fd::from(folder.as_fd()), options()));
        match first {
            Ok(_) => Ok(()),
            Err(zbus::Error::MethodError(name, _, _))
                if name.as_str() == "org.freedesktop.DBus.Error.UnknownMethod" =>
            {
                proxy
                    .call::<_, _, OwnedObjectPath>(
                        "OpenFile",
                        &("", Fd::from(folder.as_fd()), options()),
                    )
                    .map(|_| ())
                    .map_err(|e| format!("the xdg desktop portal refused the folder ({e})"))
            }
            Err(e) => Err(format!("no xdg desktop portal OpenURI ({e})")),
        }
    }

    /// Stand-in OpenURI portal: records the folder of every received descriptor (`/proc/self/fd`) – unit test and
    /// the installed ui-script `openfolder` (only on a private bus started by the test; never on a user's bus).
    pub struct StandIn {
        pub seen: std::sync::Arc<std::sync::Mutex<Vec<std::path::PathBuf>>>,
        pub log: Option<std::path::PathBuf>,
    }

    impl StandIn {
        fn record(&self, fd: &zbus::zvariant::OwnedFd) {
            use std::os::fd::AsRawFd;
            let p =
                std::fs::read_link(format!("/proc/self/fd/{}", fd.as_raw_fd())).unwrap_or_default();
            if let Some(log) = &self.log {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(log)
                {
                    let _ = writeln!(f, "{}", p.display());
                }
            }
            self.seen.lock().unwrap().push(p);
        }
    }

    #[zbus::interface(name = "org.freedesktop.portal.OpenURI")]
    impl StandIn {
        fn open_directory(
            &self,
            _parent: &str,
            fd: zbus::zvariant::OwnedFd,
            _options: HashMap<String, zbus::zvariant::OwnedValue>,
        ) -> OwnedObjectPath {
            self.record(&fd);
            OwnedObjectPath::try_from(format!("{PATH}/request/standin/dir")).unwrap()
        }
    }

    /// Serve the stand-in on the session bus named by `DBUS_SESSION_BUS_ADDRESS` (a private bus of the test).
    pub fn serve_stand_in(
        addr: &str,
        log: Option<std::path::PathBuf>,
    ) -> zbus::Result<(
        Connection,
        std::sync::Arc<std::sync::Mutex<Vec<std::path::PathBuf>>>,
    )> {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let conn = zbus::blocking::connection::Builder::address(addr)?
            .name(DEST)?
            .serve_at(
                PATH,
                StandIn {
                    seen: seen.clone(),
                    log,
                },
            )?
            .build()?;
        Ok((conn, seen))
    }
}

#[cfg(all(test, unix, not(target_os = "macos")))]
use imp::open_folder_on;
#[cfg(all(unix, not(target_os = "macos")))]
pub use imp::serve_stand_in;

/// Move the file to the recycle bin of the system (the app's [`tr_ui::snippets::Recycler`]).
pub fn recycle(file: &Path) -> Result<(), String> {
    trash::delete(file).map_err(|e| e.to_string())
}

/// Show `dir` in the system file manager (the app's [`tr_ui::FolderOpener`]).
#[allow(unsafe_code)] // G6: Win32 ShellExecuteW
pub fn open_folder(dir: &Path) -> Result<(), String> {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        imp::open_folder(dir)
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        if !dir.is_dir() {
            return Err(format!("{} is not a folder", dir.display()));
        }
        let path: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
        let verb: Vec<u16> = "open\0".encode_utf16().collect();
        // SAFETY: both strings are NUL-terminated UTF-16 buffers that outlive the call; no window handle.
        let r = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                path.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        // documented: a value greater than 32 = success
        if r as isize > 32 {
            Ok(())
        } else {
            Err(format!(
                "Windows did not open the folder (code {})",
                r as isize
            ))
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = dir;
        Err("Open folder is not available on macOS yet".into())
    }
}

#[cfg(all(test, unix, not(target_os = "macos")))]
mod tests {
    use super::*;
    use std::io::BufRead;

    /// Private bus (dbus-daemon from the test, skipped when the machine has none) + stand-in portal: the folder
    /// descriptor that arrives names the folder; a missing folder is refused before any call. The real desktop
    /// portal stays UNPROVEN here.
    #[test]
    fn stand_in_portal_receives_the_folder() {
        let Ok(mut daemon) = std::process::Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(std::process::Stdio::piped())
            .spawn()
        else {
            eprintln!("no dbus-daemon – skipped");
            return;
        };
        let mut addr = String::new();
        std::io::BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut addr)
            .unwrap();
        let addr = addr.trim().to_string();
        let (_server, seen) = serve_stand_in(&addr, None).unwrap();
        let client = zbus::blocking::connection::Builder::address(addr.as_str())
            .unwrap()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("es folder {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(open_folder_on(&client, &dir), Ok(()));
        assert_eq!(
            seen.lock().unwrap().as_slice(),
            &[std::fs::canonicalize(&dir).unwrap()]
        );
        let missing = dir.join("nope");
        assert!(open_folder_on(&client, &missing).is_err());
        assert_eq!(seen.lock().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = daemon.kill();
        let _ = daemon.wait();
    }

    #[test]
    fn no_portal_on_the_bus_is_an_error() {
        let Ok(mut daemon) = std::process::Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(std::process::Stdio::piped())
            .spawn()
        else {
            eprintln!("no dbus-daemon – skipped");
            return;
        };
        let mut addr = String::new();
        std::io::BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut addr)
            .unwrap();
        let client = zbus::blocking::connection::Builder::address(addr.trim())
            .unwrap()
            .build()
            .unwrap();
        let r = open_folder_on(&client, &std::env::temp_dir());
        assert!(r.is_err(), "{r:?}");
        let _ = daemon.kill();
        let _ = daemon.wait();
    }
}
