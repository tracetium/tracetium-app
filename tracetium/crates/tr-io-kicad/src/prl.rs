//! The hidden connection lines (ratsnest) of a KiCad board: the project's local settings file (`<project>.kicad_prl`,
//! JSON, beside the `.kicad_pro`) – QUEUE Q-123.
//!
//! KiCad keeps per-user view state of a project in that file, not in the board. The nets whose ratsnest is hidden
//! are a list of net names at `board.hidden_nets`. Where the key lives: the key name appears in public `.kicad_prl`
//! files found by a web search (2026-11-15); its place under `board` and the list-of-names shape are UNVERIFIED by
//! a run of the tool (no sample file with hidden nets in the corpus).
//!
//! Writing changes only the VALUE SPAN of `board.hidden_nets` in the file's own text (every other byte stays); a
//! file without the key gets it as the last member of `board`, a file without `board` gets that object, a project
//! without the file gets a new file holding only this value.

use crate::rules_write::{object_at, Member, Seg};
use std::path::{Path, PathBuf};

/// The local settings file of the project `file` (a `.kicad_pro`, or a board / sheet that opened alone).
pub fn prl_path(file: &Path) -> PathBuf {
    file.with_extension("kicad_prl")
}

/// The net names at `board.hidden_nets` (empty when the file has none). Err = the text is no JSON object.
pub fn hidden_nets(text: &str) -> Result<Vec<String>, String> {
    let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("the local settings file is not readable ({e})"))?;
    if !v.is_object() {
        return Err("the local settings file holds no object".into());
    }
    Ok(v.get("board")
        .and_then(|b| b.get("hidden_nets"))
        .and_then(|h| h.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default())
}

/// The list as the file holds it.
fn list_text(names: &[String]) -> String {
    let items: Vec<String> = names
        .iter()
        .map(|n| serde_json::Value::String(n.clone()).to_string())
        .collect();
    format!("[{}]", items.join(", "))
}

/// Indentation of `m` when it stands alone on its line.
fn lead_of<'a>(text: &'a str, m: &Member) -> Option<&'a str> {
    let line = text[..m.key_start].rfind('\n').map_or(0, |p| p + 1);
    let lead = &text[line..m.key_start];
    (line > 0 && lead.trim().is_empty()).then_some(lead)
}

/// `(at, insert)` that adds the member `"key": value` at the end of an object (its members, its closing brace).
fn append_member(
    text: &str,
    members: &[Member],
    close: usize,
    key: &str,
    value: &str,
) -> (usize, String) {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    match members.last() {
        Some(last) => {
            let sep = lead_of(text, last).map_or(" ".to_string(), |l| format!("{nl}{l}"));
            (last.value.1, format!(",{sep}\"{key}\": {value}"))
        }
        None => (close, format!("\"{key}\": {value}")),
    }
}

/// The file's text with `board.hidden_nets` = `names` (`text` None: no file yet). The result reads back as
/// `names`, else Err and nothing is handed out.
pub fn patch_hidden_nets(text: Option<&str>, names: &[String]) -> Result<String, String> {
    let list = list_text(names);
    let out = match text.filter(|t| !t.trim().is_empty()) {
        None => format!("{{\n  \"board\": {{\n    \"hidden_nets\": {list}\n  }}\n}}\n"),
        Some(text) => {
            hidden_nets(text)?;
            let b = text.as_bytes();
            let ctx = |e: String| format!("local settings file: {e}");
            let (root, root_close) = object_at(b, &[]).map_err(ctx)?;
            let mut out = text.to_string();
            match root.iter().find(|m| m.key == "board") {
                Some(_) => {
                    let (bm, bclose) = object_at(b, &[Seg::Key("board")]).map_err(ctx)?;
                    match bm.iter().find(|m| m.key == "hidden_nets") {
                        Some(h) => out.replace_range(h.value.0..h.value.1, &list),
                        None => {
                            let (at, ins) = append_member(text, &bm, bclose, "hidden_nets", &list);
                            out.insert_str(at, &ins);
                        }
                    }
                }
                None => {
                    let (at, ins) = append_member(
                        text,
                        &root,
                        root_close,
                        "board",
                        &format!("{{ \"hidden_nets\": {list} }}"),
                    );
                    out.insert_str(at, &ins);
                }
            }
            out
        }
    };
    let back = hidden_nets(&out)?;
    if back != names {
        return Err(format!(
            "the changed local settings file would hold {back:?} instead of {names:?}"
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(n: &[&str]) -> Vec<String> {
        n.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn reads_the_list_and_an_absent_one_is_empty() {
        let t = "{\n  \"board\": {\n    \"active_layer\": 0,\n    \"hidden_nets\": [\n      \"GND\",\n      \"/SIG\"\n    ],\n    \"visible_items\": []\n  },\n  \"meta\": { \"filename\": \"a.kicad_prl\", \"version\": 3 }\n}\n";
        assert_eq!(hidden_nets(t).unwrap(), v(&["GND", "/SIG"]));
        assert!(hidden_nets("{\"meta\": {}}").unwrap().is_empty());
        assert!(hidden_nets("[1]").is_err());
        assert!(hidden_nets("not json").is_err());
    }

    #[test]
    fn replaces_only_the_value_span() {
        let t = "{\r\n  \"board\": {\r\n    \"active_layer\": 0,\r\n    \"hidden_nets\": [],\r\n    \"visible_items\": [1, 2]\r\n  },\r\n  \"meta\": {\r\n    \"version\": 3\r\n  }\r\n}\r\n";
        let out = patch_hidden_nets(Some(t), &v(&["GND", "a\"b"])).unwrap();
        assert_eq!(
            out,
            t.replace(
                "\"hidden_nets\": []",
                "\"hidden_nets\": [\"GND\", \"a\\\"b\"]"
            )
        );
        // and back to none
        assert_eq!(patch_hidden_nets(Some(&out), &[]).unwrap(), t);
    }

    #[test]
    fn inserts_the_key_or_the_board_object_in_the_file_s_layout() {
        let t = "{\n  \"board\": {\n    \"active_layer\": 0\n  },\n  \"meta\": {\n    \"version\": 3\n  }\n}\n";
        let out = patch_hidden_nets(Some(t), &v(&["GND"])).unwrap();
        assert_eq!(
            out,
            "{\n  \"board\": {\n    \"active_layer\": 0,\n    \"hidden_nets\": [\"GND\"]\n  },\n  \"meta\": {\n    \"version\": 3\n  }\n}\n"
        );
        let t = "{\n  \"meta\": {\n    \"version\": 3\n  }\n}\n";
        let out = patch_hidden_nets(Some(t), &v(&["GND"])).unwrap();
        assert_eq!(hidden_nets(&out).unwrap(), v(&["GND"]));
        assert!(out.starts_with("{\n  \"meta\": {\n    \"version\": 3\n  },\n  \"board\": "));
        let out = patch_hidden_nets(None, &v(&["X"])).unwrap();
        assert_eq!(hidden_nets(&out).unwrap(), v(&["X"]));
        assert!(patch_hidden_nets(Some("[]"), &v(&["X"])).is_err());
    }
}
