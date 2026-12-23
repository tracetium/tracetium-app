//! Lock files: the mark the other program leaves beside a sheet or board it has open.
//!
//! Observed with release 7.0.11 run as a black box (its schematic and board editors in a window): while a file
//! `name.kicad_sch` / `name.kicad_pcb` is open, a file `~name.kicad_sch.lck` / `~name.kicad_pcb.lck` lies beside it
//! and holds one JSON object, `{"hostname":"…","username":"…"}`. A program that is ended by force leaves the file
//! behind. When the editor opens a file whose lock names ANOTHER host or user it asks "… is already open –
//! Open Anyway / Cancel"; a lock that names its own host and user is taken over without a question; more keys in
//! the object do not disturb it.
//!
//! This module only reads such a file. Nothing here creates or removes one.

use std::path::{Path, PathBuf};

/// Who a lock file names.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Holder {
    /// Empty when the lock file does not say (unreadable, another form).
    pub hostname: String,
    pub username: String,
}

impl Holder {
    /// `user alice on otherpc`, or `another session` when the lock file names nobody.
    pub fn who(&self) -> String {
        match (self.username.is_empty(), self.hostname.is_empty()) {
            (false, false) => format!("user {} on {}", self.username, self.hostname),
            (false, true) => format!("user {}", self.username),
            (true, false) => format!("on {}", self.hostname),
            (true, true) => "another session".to_string(),
        }
    }
}

/// The lock file of `file`: `~<file name>.lck` in the same folder.
pub fn lock_path(file: &Path) -> PathBuf {
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    file.with_file_name(format!("~{name}.lck"))
}

/// The lock file's own name (for messages).
pub fn lock_name(file: &Path) -> String {
    lock_path(file)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Who holds `file` open, when its lock file is there. A lock file that cannot be read or holds something else
/// still counts: it names nobody.
pub fn holder(file: &Path) -> Option<Holder> {
    let p = lock_path(file);
    if !p.is_file() {
        return None;
    }
    let text = std::fs::read(&p)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    Some(parse(&text))
}

/// Read the two names out of a lock file's text (a flat JSON object; other keys are skipped).
pub fn parse(text: &str) -> Holder {
    Holder {
        hostname: string_value(text, "hostname").unwrap_or_default(),
        username: string_value(text, "username").unwrap_or_default(),
    }
}

/// The string value of `key` in a flat JSON object. Escapes of JSON strings are decoded (`\uXXXX` for the basic
/// plane only – a pair of surrogates becomes two replacement marks).
fn string_value(text: &str, key: &str) -> Option<String> {
    let b: Vec<char> = text.chars().collect();
    let mut i = 0;
    // walk the strings of the text in order: a string followed by `:` is a key
    while i < b.len() {
        if b[i] != '"' {
            i += 1;
            continue;
        }
        let (s, end) = read_string(&b, i)?;
        let mut j = end;
        while j < b.len() && b[j].is_whitespace() {
            j += 1;
        }
        if j < b.len() && b[j] == ':' {
            j += 1;
            while j < b.len() && b[j].is_whitespace() {
                j += 1;
            }
            if j < b.len() && b[j] == '"' {
                let (v, vend) = read_string(&b, j)?;
                if s == key {
                    return Some(v);
                }
                i = vend;
                continue;
            }
            if s == key {
                return None;
            }
        }
        i = end;
    }
    None
}

/// The JSON string that starts at the quote `b[at]`: its value and the index after its closing quote.
fn read_string(b: &[char], at: usize) -> Option<(String, usize)> {
    let mut out = String::new();
    let mut i = at + 1;
    while i < b.len() {
        match b[i] {
            '"' => return Some((out, i + 1)),
            '\\' => {
                i += 1;
                match *b.get(i)? {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    'b' => out.push('\u{8}'),
                    'f' => out.push('\u{c}'),
                    'u' => {
                        let hex: String = b.get(i + 1..i + 5)?.iter().collect();
                        let n = u32::from_str_radix(&hex, 16).ok()?;
                        out.push(char::from_u32(n).unwrap_or('\u{fffd}'));
                        i += 4;
                    }
                    c => out.push(c),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lock_file_lies_beside_the_file_with_a_tilde_in_front() {
        assert_eq!(
            lock_path(Path::new("/p/demo.kicad_sch")),
            Path::new("/p/~demo.kicad_sch.lck")
        );
        assert_eq!(
            lock_name(Path::new("b/board.kicad_pcb")),
            "~board.kicad_pcb.lck"
        );
    }

    #[test]
    fn the_two_names_are_read_whatever_else_the_object_holds() {
        // the text the other program wrote in the black-box run
        let h = parse(r#"{"hostname":"vm","username":"root"}"#);
        assert_eq!((h.hostname.as_str(), h.username.as_str()), ("vm", "root"));
        assert_eq!(h.who(), "user root on vm");
        // other order, white space, more keys, a value that looks like a key, escapes
        let h = parse(
            "{ \"pid\": 12, \"note\": \"hostname\", \"username\" : \"al\\\"ice\\u00e9\",\n \"hostname\":\"pc\\\\1\" }",
        );
        assert_eq!(
            (h.hostname.as_str(), h.username.as_str()),
            ("pc\\1", "al\"iceé")
        );
        // nothing useful: still a holder, it names nobody
        for t in ["", "{}", "not json", "{\"hostname\":", "{\"hostname\":5}"] {
            assert_eq!(parse(t), Holder::default(), "{t:?}");
        }
        assert_eq!(Holder::default().who(), "another session");
        assert_eq!(parse(r#"{"username":"a"}"#).who(), "user a");
    }

    #[test]
    fn a_lock_file_on_disk_names_its_holder() {
        let d = std::env::temp_dir().join(format!("tr_kicad_lock_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("x.kicad_sch");
        assert_eq!(holder(&f), None);
        std::fs::write(
            lock_path(&f),
            r#"{"hostname":"otherpc","username":"alice"}"#,
        )
        .unwrap();
        assert_eq!(holder(&f).unwrap().who(), "user alice on otherpc");
        // bytes that are no text: the file is there, so somebody holds it
        std::fs::write(lock_path(&f), [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(holder(&f), Some(Holder::default()));
        // the board beside it has its own lock
        assert_eq!(holder(&d.join("x.kicad_pcb")), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
