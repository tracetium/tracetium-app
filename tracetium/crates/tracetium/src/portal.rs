//! File › Open Project… (and Browse… of Create Project / Save As) on Linux / BSD: the xdg desktop portal FileChooser
//! called directly over the D-Bus session
//! bus (zbus, MIT – already in the tree through AccessKit). Audit F-E03: the previous dialog library fell back to
//! starting a helper program when the portal was missing; this module never starts a process – no portal means
//! `Err(reason)` and the app shows its own Open Project window.
//!
//! Protocol (xdg-desktop-portal documentation, org.freedesktop.portal.FileChooser / org.freedesktop.portal.Request):
//! `OpenFile(parent_window s, title s, options a{sv}) -> handle o`; the result arrives as the `Response(u, a{sv})`
//! signal on the request object `/org/freedesktop/portal/desktop/request/<sender>/<handle_token>` (sender = the
//! unique bus name without ':' and with '.' → '_'); response 0 = success with `uris` (as), 1 = cancelled, 2 = other.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use zbus::blocking::{Connection, MessageIterator, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const DEST: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const IFACE: &str = "org.freedesktop.portal.FileChooser";

/// One filter: name + glob patterns (`*.PrjPcb`).
pub type Filter<'a> = (&'a str, &'a [&'a str]);

/// Session bus addresses that would make the D-Bus library start a program (`unixexec:`) are refused.
pub(crate) fn session_address_spawns(addr: Option<&str>) -> bool {
    addr.is_some_and(|a| {
        a.split(';')
            .any(|part| part.trim_start().starts_with("unixexec:"))
    })
}

/// `file:///a%20b/c.PrjPcb` → `/a b/c.PrjPcb` (portal results are file URIs, percent-encoded).
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    use std::os::unix::ffi::OsStringExt;
    Some(PathBuf::from(std::ffi::OsString::from_vec(out)))
}

fn request_path(unique_name: &str, token: &str) -> String {
    let sender = unique_name.trim_start_matches(':').replace('.', "_");
    format!("{PATH}/request/{sender}/{token}")
}

fn response_iter(conn: &Connection, path: &str) -> zbus::Result<MessageIterator> {
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.portal.Request")?
        .member("Response")?
        .path(path.to_string())?
        .build();
    MessageIterator::for_match_rule(rule, conn, Some(4))
}

/// Ask the portal for one file. `Ok(None)` = the user cancelled; `Err` = no usable portal (reason for the user).
pub fn open_file(
    title: &str,
    filters: &[Filter<'_>],
    start: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    if session_address_spawns(std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().as_deref()) {
        return Err("the D-Bus session address would start a program".into());
    }
    let conn = Connection::session().map_err(|e| format!("no D-Bus session bus ({e})"))?;
    open_file_on(&conn, title, filters, start)
}

/// [`open_file`] on a given bus connection (tests use a private bus with a stand-in portal).
pub fn open_file_on(
    conn: &Connection,
    title: &str,
    filters: &[Filter<'_>],
    start: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    request_on(conn, "OpenFile", title, filters, start, false, None)
}

/// Ask the portal for one FOLDER (QUEUE Q-028: Create Project › Browse…): the file chooser with its `directory`
/// option. `Ok(None)` = cancelled; `Err` = no usable portal (the app then shows its own folder window).
pub fn open_folder(title: &str, start: Option<&Path>) -> Result<Option<PathBuf>, String> {
    if session_address_spawns(std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().as_deref()) {
        return Err("the D-Bus session address would start a program".into());
    }
    let conn = Connection::session().map_err(|e| format!("no D-Bus session bus ({e})"))?;
    open_folder_on(&conn, title, start)
}

/// [`open_folder`] on a given bus connection.
pub fn open_folder_on(
    conn: &Connection,
    title: &str,
    start: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    request_on(conn, "OpenFile", title, &[], start, true, None)
}

/// Ask the portal for a file name to save under (QUEUE Q-031: Save As / Save Copy As › Browse…): the file chooser's
/// `SaveFile` with the suggested `name`, the start folder and the filters. `Ok(None)` = cancelled; `Err` = no usable
/// portal (the app then shows its own folder window).
pub fn save_file(
    title: &str,
    name: &str,
    filters: &[Filter<'_>],
    start: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    if session_address_spawns(std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().as_deref()) {
        return Err("the D-Bus session address would start a program".into());
    }
    let conn = Connection::session().map_err(|e| format!("no D-Bus session bus ({e})"))?;
    save_file_on(&conn, title, name, filters, start)
}

/// [`save_file`] on a given bus connection.
pub fn save_file_on(
    conn: &Connection,
    title: &str,
    name: &str,
    filters: &[Filter<'_>],
    start: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    request_on(conn, "SaveFile", title, filters, start, false, Some(name))
}

/// One request of the file chooser portal: `OpenFile` (a file, or a folder with `directory`) or `SaveFile` (with the
/// suggested `current_name`).
fn request_on(
    conn: &Connection,
    method: &str,
    title: &str,
    filters: &[Filter<'_>],
    start: Option<&Path>,
    directory: bool,
    current_name: Option<&str>,
) -> Result<Option<PathBuf>, String> {
    let conn = conn.clone();
    let unique = conn
        .unique_name()
        .map(|n| n.to_string())
        .ok_or_else(|| "no D-Bus name".to_string())?;
    let token = format!(
        "tracetium_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0)
    );
    let expected = request_path(&unique, &token);
    // subscribe before the call: a fast portal may answer before OpenFile returns
    let mut responses =
        response_iter(&conn, &expected).map_err(|e| format!("D-Bus match rule failed ({e})"))?;
    let proxy =
        Proxy::new(&conn, DEST, PATH, IFACE).map_err(|e| format!("no xdg desktop portal ({e})"))?;
    let filter_list: Vec<(String, Vec<(u32, String)>)> = filters
        .iter()
        .map(|(name, globs)| {
            (
                name.to_string(),
                globs.iter().map(|g| (0u32, g.to_string())).collect(),
            )
        })
        .collect();
    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("handle_token", Value::from(token.as_str()));
    options.insert("modal", Value::from(true));
    if let Some(n) = current_name {
        options.insert("current_name", Value::from(n));
    } else {
        options.insert("multiple", Value::from(false));
    }
    if directory {
        // file chooser portal version 3 and later; an older portal ignores it and offers files
        options.insert("directory", Value::from(true));
    } else {
        if let Some(first) = filter_list.first().cloned() {
            options.insert("current_filter", Value::from(first));
        }
        options.insert("filters", Value::from(filter_list));
    }
    if let Some(dir) = start {
        use std::os::unix::ffi::OsStrExt;
        let mut bytes = dir.as_os_str().as_bytes().to_vec();
        bytes.push(0); // the portal expects a NUL-terminated byte string
        options.insert("current_folder", Value::from(bytes));
    }
    let handle: OwnedObjectPath = proxy
        .call(method, &("", title, options))
        .map_err(|e| format!("no xdg desktop portal file chooser ({e})"))?;
    if handle.as_str() != expected {
        // portals older than handle_token support answer on their own request path
        responses = response_iter(&conn, handle.as_str())
            .map_err(|e| format!("D-Bus match rule failed ({e})"))?;
    }
    let Some(msg) = responses.next() else {
        return Err("the portal closed the request without an answer".into());
    };
    let msg = msg.map_err(|e| format!("portal reply failed ({e})"))?;
    let (code, results): (u32, HashMap<String, OwnedValue>) = msg
        .body()
        .deserialize()
        .map_err(|e| format!("portal reply not understood ({e})"))?;
    if code != 0 {
        return Ok(None);
    }
    let uris: Vec<String> = results
        .get("uris")
        .and_then(|v| Vec::<String>::try_from(v.try_clone().ok()?).ok())
        .unwrap_or_default();
    Ok(uris.first().and_then(|u| uri_to_path(u)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uris_decode_to_paths() {
        assert_eq!(
            uri_to_path("file:///home/u/My%20Board/a.PrjPcb"),
            Some(PathBuf::from("/home/u/My Board/a.PrjPcb"))
        );
        assert_eq!(
            uri_to_path("file:///x/%C5%A1.PrjPcb"),
            Some(PathBuf::from("/x/š.PrjPcb"))
        );
        assert_eq!(uri_to_path("https://x/y"), None);
        assert_eq!(uri_to_path("file:///bad%2"), Some(PathBuf::from("/bad%2")));
    }

    #[test]
    fn request_path_follows_the_portal_rule() {
        assert_eq!(
            request_path(":1.42", "tok"),
            "/org/freedesktop/portal/desktop/request/1_42/tok"
        );
    }

    #[test]
    fn unixexec_session_addresses_are_refused() {
        assert!(session_address_spawns(Some("unixexec:path=/bin/x")));
        assert!(session_address_spawns(Some(
            "unix:path=/run/bus;unixexec:path=/bin/x"
        )));
        assert!(!session_address_spawns(Some(
            "unix:path=/run/user/1000/bus"
        )));
        assert!(!session_address_spawns(None));
    }

    /// Stand-in portal on a private bus (dbus-daemon from the test, skipped when the test machine has none): checks
    /// the request this module sends (handle_token, filters, current_folder) and that a Response with a file URI
    /// comes back as the path, and response 1 as "cancelled". The real desktop portal stays UNPROVEN here.
    #[test]
    fn stand_in_portal_answers_with_a_file_and_a_cancel() {
        use std::io::BufRead;
        use std::sync::{Arc, Mutex};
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

        #[derive(Default)]
        struct Seen {
            token: String,
            filters: usize,
            folder: Vec<u8>,
            directory: bool,
            method: String,
            name: String,
        }
        struct Mock {
            seen: Arc<Mutex<Seen>>,
            code: Arc<Mutex<u32>>,
        }
        impl Mock {
            fn answer(
                &self,
                method: &str,
                sender: &str,
                conn: &zbus::Connection,
                options: HashMap<String, OwnedValue>,
            ) -> OwnedObjectPath {
                let get_s = |k: &str| -> String {
                    options
                        .get(k)
                        .map(|v| v.try_clone().unwrap().try_into().unwrap())
                        .unwrap_or_default()
                };
                let token = get_s("handle_token");
                let name = get_s("current_name");
                let filters: Vec<(String, Vec<(u32, String)>)> = options
                    .get("filters")
                    .map(|v| v.try_clone().unwrap().try_into().unwrap())
                    .unwrap_or_default();
                let directory: bool = options
                    .get("directory")
                    .map(|v| v.try_clone().unwrap().try_into().unwrap())
                    .unwrap_or(false);
                let folder: Vec<u8> = options
                    .get("current_folder")
                    .map(|v| v.try_clone().unwrap().try_into().unwrap())
                    .unwrap_or_default();
                let path = request_path(sender, &token);
                *self.seen.lock().unwrap() = Seen {
                    token,
                    filters: filters.len(),
                    folder,
                    directory,
                    method: method.to_string(),
                    name,
                };
                let mut results: HashMap<&str, Value<'_>> = HashMap::new();
                results.insert(
                    "uris",
                    Value::from(vec!["file:///tmp/My%20Board/Demo.PrjPcb".to_string()]),
                );
                let code = *self.code.lock().unwrap();
                let c = conn.clone();
                let p = path.clone();
                // answer after the method reply, like a real portal
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    zbus::block_on(c.emit_signal(
                        None::<&str>,
                        p.as_str(),
                        "org.freedesktop.portal.Request",
                        "Response",
                        &(code, results),
                    ))
                    .unwrap();
                });
                OwnedObjectPath::try_from(path).unwrap()
            }
        }
        #[zbus::interface(name = "org.freedesktop.portal.FileChooser")]
        impl Mock {
            fn open_file(
                &self,
                #[zbus(header)] hdr: zbus::message::Header<'_>,
                #[zbus(connection)] conn: &zbus::Connection,
                _parent: &str,
                _title: &str,
                options: HashMap<String, OwnedValue>,
            ) -> OwnedObjectPath {
                self.answer("OpenFile", hdr.sender().unwrap().as_str(), conn, options)
            }
            fn save_file(
                &self,
                #[zbus(header)] hdr: zbus::message::Header<'_>,
                #[zbus(connection)] conn: &zbus::Connection,
                _parent: &str,
                _title: &str,
                options: HashMap<String, OwnedValue>,
            ) -> OwnedObjectPath {
                self.answer("SaveFile", hdr.sender().unwrap().as_str(), conn, options)
            }
        }
        let seen = Arc::new(Mutex::new(Seen::default()));
        let code = Arc::new(Mutex::new(0u32));
        let _server = zbus::blocking::connection::Builder::address(addr.as_str())
            .unwrap()
            .name(DEST)
            .unwrap()
            .serve_at(
                PATH,
                Mock {
                    seen: seen.clone(),
                    code: code.clone(),
                },
            )
            .unwrap()
            .build()
            .unwrap();
        let client = zbus::blocking::connection::Builder::address(addr.as_str())
            .unwrap()
            .build()
            .unwrap();
        let filters: [Filter<'_>; 2] = [("Projects", &["*.PrjPcb"]), ("All files", &["*"])];
        let got = open_file_on(&client, "Open Project", &filters, Some(Path::new("/tmp/x")));
        assert_eq!(got, Ok(Some(PathBuf::from("/tmp/My Board/Demo.PrjPcb"))));
        {
            let s = seen.lock().unwrap();
            assert!(s.token.starts_with("tracetium_"));
            assert_eq!(s.filters, 2);
            assert_eq!(s.folder, b"/tmp/x\0".to_vec());
            assert!(!s.directory, "a file request");
        }
        // QUEUE Q-028: the folder request – `directory` set, no filters, the start folder passed on
        let got = open_folder_on(&client, "Choose Folder", Some(Path::new("/tmp/y")));
        assert_eq!(got, Ok(Some(PathBuf::from("/tmp/My Board/Demo.PrjPcb"))));
        {
            let s = seen.lock().unwrap();
            assert!(s.directory, "a folder request");
            assert_eq!(s.filters, 0);
            assert_eq!(s.folder, b"/tmp/y\0".to_vec());
        }
        // QUEUE Q-031: the save request – SaveFile with the suggested name, the document filter and the start folder
        let sch: [Filter<'_>; 1] = [("Schematic document (*.SchDoc)", &["*.SchDoc"])];
        let got = save_file_on(
            &client,
            "Save As",
            "Child.SchDoc",
            &sch,
            Some(Path::new("/tmp/z")),
        );
        assert_eq!(got, Ok(Some(PathBuf::from("/tmp/My Board/Demo.PrjPcb"))));
        {
            let s = seen.lock().unwrap();
            assert_eq!(s.method, "SaveFile");
            assert_eq!(s.name, "Child.SchDoc");
            assert_eq!(s.filters, 1);
            assert!(!s.directory);
            assert_eq!(s.folder, b"/tmp/z\0".to_vec());
        }
        *code.lock().unwrap() = 1;
        assert_eq!(
            open_file_on(&client, "Open Project", &filters, None),
            Ok(None)
        );
        assert_eq!(
            save_file_on(&client, "Save As", "a.PcbDoc", &sch, None),
            Ok(None)
        );
        let _ = daemon.kill();
        let _ = daemon.wait();
    }

    /// No session bus at all (headless CI box): a reason, no dialog, no process.
    #[test]
    fn no_session_bus_is_an_error_not_a_helper_program() {
        // this test module is the only user of the variable in this test binary
        std::env::set_var(
            "DBUS_SESSION_BUS_ADDRESS",
            "unix:path=/nonexistent/tracetium-test-bus",
        );
        let r = open_file("Open Project", &[("Projects", &["*.PrjPcb"])], None);
        assert!(r.is_err(), "{r:?}");
        let r = open_folder("Choose Folder", None);
        assert!(r.is_err(), "{r:?}");
        let r = save_file("Save As", "a.SchDoc", &[("Schematic", &["*.SchDoc"])], None);
        assert!(r.is_err(), "{r:?}");
    }
}
